//! Tic del combate en el mundo: criaturas que piensan, pegan y mueren, proyectiles,
//! orbes y explosiones de creeper. Avisa a todos y deja en el buzón de cada jugador el
//! daño que le toca; lo aplica su sesión (escudo, armadura y empuje).

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use crate::application::codec::{frame, packet};
use crate::domain::combat::damage::DamageKind;
use crate::domain::combat::packets::{self as combat_packets, CombatPacket};
use crate::domain::experience::{self as xp, ExperienceOrb};
use crate::domain::flat_world::BLOCK_STATE_AIR;
use crate::domain::mobs::{
    self, Mob, MobDeath, MobEvents, MobExplosion, MobKind, MobTarget, XpReward,
};
use crate::domain::projectiles::{Projectile, ProjectileKind, Shooter, ENDER_PEARL_DAMAGE};
use crate::domain::survival::ITEM_ENTITY_TYPE;
use crate::domain::tnt;
use crate::domain::world_state::{MobHit, OrbEvents, ProjectileEvents};
use crate::domain::{
    light_dependents, BlockCoord, ClientboundPacket, GroundDrop, ItemStack, Uuid, WorldState,
};
use crate::ports::{
    BlockBreak, BlockDrops, Broadcaster, EntityDeath, EntityDrops, JsonEncoder, PlayerDamage,
    PlayerRegistry,
};

/// Fuentes de botín que usa el tic: bloques (para lo que rompe un creeper) y criaturas.
#[derive(Clone, Copy, Default)]
pub struct Loot<'a> {
    pub blocks: Option<&'a dyn BlockDrops>,
    pub entities: Option<&'a dyn EntityDrops>,
}

/// Nombre en español de cada criatura, para los mensajes de muerte.
fn display_name(kind: MobKind) -> &'static str {
    match kind {
        MobKind::Cow => "una vaca",
        MobKind::Pig => "un cerdo",
        MobKind::Sheep => "una oveja",
        MobKind::Chicken => "una gallina",
        MobKind::Zombie => "un zombi",
        MobKind::Skeleton => "un esqueleto",
        MobKind::Spider => "una araña",
        MobKind::Creeper => "un creeper",
        MobKind::Enderman => "un enderman",
    }
}

fn send<B: Broadcaster, E: JsonEncoder>(broadcaster: &B, encoder: &E, value: &ClientboundPacket) {
    if let Ok(payload) = packet::encode_clientbound(value, encoder) {
        broadcaster.broadcast(frame::encode(&payload));
    }
}

/// Los jugadores tal como los ve la IA, con su vulnerabilidad del registro.
pub fn targets<P: PlayerRegistry>(players: &P) -> Vec<MobTarget> {
    players
        .snapshot()
        .iter()
        .map(|player| MobTarget {
            entity_id: player.entity_id,
            x: player.x,
            y: player.y,
            z: player.z,
            yaw: player.yaw,
            pitch: player.pitch,
            vulnerable: players.is_vulnerable(player.entity_id),
        })
        .collect()
}

/// Un tic entero: criaturas, proyectiles, orbes y explosiones.
pub fn tick<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    loot: Loot,
) {
    tick_for(world, players, &|_| true, broadcaster, encoder, loot);
}

/// Como `tick`, pero las criaturas solo ven a los jugadores que `here` acepta (los de
/// la dimensión de este mundo).
pub fn tick_for<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    here: &dyn Fn(i32) -> bool,
    broadcaster: &B,
    encoder: &E,
    loot: Loot,
) {
    let mut targets = targets(players);
    targets.retain(|target| here(target.entity_id));
    let (mob_events, projectile_events, orb_events) = {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        let mob_events = guard.step_creatures(&targets, || players.allocate_entity_id());
        let projectile_events = guard.step_projectiles(&targets, || players.allocate_entity_id());
        let orb_events = guard.step_orbs(&targets);
        (mob_events, projectile_events, orb_events)
    };
    let names: Vec<(i32, MobKind)> = {
        let guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        guard
            .mobs()
            .iter()
            .map(|mob| (mob.entity_id, mob.kind))
            .collect()
    };
    let kind_of = |id: i32| {
        names
            .iter()
            .find(|(entity, _)| *entity == id)
            .map(|(_, kind)| *kind)
    };
    publish_mobs(world, players, broadcaster, encoder, &mob_events, loot);
    publish_projectiles(players, broadcaster, encoder, &projectile_events, &kind_of);
    publish_orbs(broadcaster, encoder, &orb_events);
}

/// Anuncia lo que hicieron las criaturas y reparte golpes, muertes y explosiones.
fn publish_mobs<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    events: &MobEvents,
    loot: Loot,
) {
    for mob in &events.added {
        announce_mob(broadcaster, encoder, mob);
    }
    for mob in &events.moved {
        send(broadcaster, encoder, &mobs::sync_packet(mob));
    }
    for data in &events.data {
        send(broadcaster, encoder, data);
    }
    for (entity_id, name, source) in &events.sounds {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::EntitySound {
                name,
                source: *source,
                entity_id: *entity_id,
                volume: 1.0,
                pitch: 1.0,
                seed: i64::from(*entity_id),
            }),
        );
    }
    for (entity_id, kind) in &events.hurt {
        damage_event(broadcaster, encoder, *entity_id, *kind, None);
    }
    for attack in &events.attacks {
        let Some(victim) = players.get(attack.target) else {
            continue;
        };
        let mut damage = PlayerDamage::new(
            attack.damage,
            format!(
                "{} fue asesinado por {}",
                victim.name,
                display_name(attack.kind)
            ),
        )
        .with_kind(DamageKind::MobAttack);
        damage.attacker = Some(attack.mob_id);
        damage.from_mob = true;
        damage.source = Some(attack.from);
        players.enqueue_damage(attack.target, damage);
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::Swing {
                entity_id: attack.mob_id,
                hand: 0,
                kind: 1,
                duration: 6,
            }),
        );
    }
    for death in &events.deaths {
        bury(world, players, broadcaster, encoder, death, loot.entities);
    }
    for &(x, y, z, item_id) in &events.laid {
        drop_item(
            world,
            players,
            broadcaster,
            encoder,
            (x, y, z),
            ItemStack::one(item_id),
        );
    }
    for &(x, y, z, points) in &events.experience {
        award(world, players, broadcaster, encoder, (x, y, z), points);
    }
    for explosion in &events.explosions {
        explode(world, players, broadcaster, encoder, explosion, loot.blocks);
    }
    for (entity_id, event) in &events.entity_events {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::EntityEvent {
                entity_id: *entity_id,
                event: *event,
            }),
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

fn announce_mob<B: Broadcaster, E: JsonEncoder>(broadcaster: &B, encoder: &E, mob: &Mob) {
    send(broadcaster, encoder, &mobs::add_packet(mob));
    send(broadcaster, encoder, &mobs::sync_packet(mob));
    if let Some(data) = mobs::data_packet(mob) {
        send(broadcaster, encoder, &data);
    }
}

fn damage_event<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    entity_id: i32,
    kind: DamageKind,
    cause: Option<i32>,
) {
    send(
        broadcaster,
        encoder,
        &ClientboundPacket::Combat(CombatPacket::DamageEvent {
            entity_id,
            damage_type: damage_type_index(kind),
            cause_id: cause,
            direct_id: cause,
            position: None,
        }),
    );
}

/// Índice de un tipo de daño en el registro sincronizado: la carpeta `damage_type` del
/// data pack ordenada por nombre (como lo manda `RegistryData`).
fn damage_type_index(kind: DamageKind) -> i32 {
    DAMAGE_TYPES
        .iter()
        .position(|name| *name == kind.registry_name().trim_start_matches("minecraft:"))
        .map_or(0, |index| index as i32)
}

/// Los 51 tipos de daño de 26.3 en orden alfabético.
const DAMAGE_TYPES: [&str; 51] = [
    "arrow",
    "bad_respawn_point",
    "cactus",
    "campfire",
    "cramming",
    "dragon_breath",
    "drown",
    "dry_out",
    "ender_pearl",
    "explosion",
    "fall",
    "falling_anvil",
    "falling_block",
    "falling_stalactite",
    "fireball",
    "fireworks",
    "fly_into_wall",
    "freeze",
    "generic",
    "generic_kill",
    "hot_floor",
    "in_fire",
    "in_wall",
    "indirect_magic",
    "lava",
    "lightning_bolt",
    "mace_smash",
    "magic",
    "mob_attack",
    "mob_attack_no_aggro",
    "mob_projectile",
    "on_fire",
    "out_of_world",
    "outside_border",
    "player_attack",
    "player_explosion",
    "sonic_boom",
    "spear",
    "spit",
    "stalagmite",
    "starve",
    "sting",
    "sulfur_cube_hot",
    "sweet_berry_bush",
    "thorns",
    "thrown",
    "trident",
    "unattributed_fireball",
    "wind_charge",
    "wither",
    "wither_skull",
];

/// Muerte de una criatura: animación, botín de su tabla y experiencia si la mató un jugador.
fn bury<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    death: &MobDeath,
    tables: Option<&dyn EntityDrops>,
) {
    let mob = death.mob;
    send(
        broadcaster,
        encoder,
        &ClientboundPacket::Combat(CombatPacket::EntityEvent {
            entity_id: mob.entity_id,
            event: combat_packets::EVENT_DEATH,
        }),
    );
    let killer = death.killer.and_then(|id| players.get(id));
    let weapon = killer
        .as_ref()
        .and_then(|player| (!player.held.is_empty()).then_some(player.held));
    let stacks = tables
        .and_then(|tables| {
            tables.drops(&EntityDeath {
                entity_type: mob.kind.name(),
                killed_by_player: killer.is_some(),
                weapon,
                on_fire: mob.fire_ticks > 0,
                baby: mob.is_baby(),
                damage_type: if killer.is_some() {
                    "minecraft:player_attack"
                } else {
                    "minecraft:generic"
                },
                direct_attacker: killer.as_ref().map(|_| "player"),
            })
        })
        .unwrap_or_default();
    let at = (mob.x, mob.y + 0.5, mob.z);
    for stack in stacks {
        drop_item(world, players, broadcaster, encoder, at, stack);
    }
    if killer.is_some() && !mob.is_baby() {
        let points = match mob.kind.stats().xp {
            XpReward::Fixed(points) => points,
            XpReward::Animal => {
                1 + world.lock().unwrap_or_else(PoisonError::into_inner).roll(3) as i32
            }
        };
        award(world, players, broadcaster, encoder, at, points);
    }
}

/// Un objeto en el suelo, visible para todos.
fn drop_item<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    at: (f64, f64, f64),
    stack: ItemStack,
) {
    let entity_id = players.allocate_entity_id();
    let drop = GroundDrop::new(
        entity_id,
        Uuid::from_u128(0xD000_0000_0000_0000 | u128::from(entity_id as u32)),
        at.0,
        at.1,
        at.2,
        stack,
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
            item: stack,
        },
    );
    world
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .reveal_drop(entity_id);
}

/// Orbes de experiencia en un punto.
fn award<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    at: (f64, f64, f64),
    points: i32,
) {
    let orbs = world
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .award_experience(at, points, || players.allocate_entity_id());
    for orb in orbs {
        send(broadcaster, encoder, &orb_packet(&orb));
    }
}

/// El orbe se muestra con su valor en el campo de datos.
pub fn orb_packet(orb: &ExperienceOrb) -> ClientboundPacket {
    ClientboundPacket::Combat(CombatPacket::Spawn {
        entity_id: orb.entity_id,
        uuid: Uuid::from_u128(0xE000_0000_0000_0000 | u128::from(orb.entity_id as u32)),
        entity_type: xp::ORB_ENTITY_TYPE,
        position: (orb.x, orb.y, orb.z),
        velocity: (orb.vx, orb.vy, orb.vz),
        yaw: 0.0,
        pitch: 0.0,
        data: orb.value,
    })
}

/// Celdas de una explosión esférica de radio `radius`.
pub fn blast_cells(center: BlockCoord, radius: i32) -> Vec<BlockCoord> {
    let mut cells = Vec::new();
    for dx in -radius..=radius {
        for dy in -radius..=radius {
            for dz in -radius..=radius {
                if dx * dx + dy * dy + dz * dz <= radius * radius {
                    cells.push(center.offset((dx, dy, dz)));
                }
            }
        }
    }
    cells
}

/// Daño de `ServerExplosion` a distancia `distance` con la exposición dada.
pub fn blast_damage(radius: f32, distance: f64, exposure: f64) -> f32 {
    let diameter = f64::from(radius) * 2.0;
    let impact = (1.0 - distance / diameter) * exposure.clamp(0.0, 1.0);
    if impact <= 0.0 {
        return 0.0;
    }
    ((impact * impact + impact) / 2.0 * 7.0 * diameter + 1.0).floor() as f32
}

/// La explosión de un creeper: rompe bloques (con su botín), daña a jugadores y criaturas.
fn explode<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    explosion: &MobExplosion,
    tables: Option<&dyn BlockDrops>,
) {
    let center = explosion.center;
    let at = (center.0, center.1 + 0.85, center.2);
    let cell = BlockCoord::new(
        center.0.floor() as i32,
        center.1.floor() as i32,
        center.2.floor() as i32,
    );
    let radius = explosion.radius;
    let mut updates = Vec::new();
    let mut loot = Vec::new();
    let mut hurt = Vec::new();
    {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        for target in blast_cells(cell, radius as i32) {
            let state = guard.block_state(target);
            if state == BLOCK_STATE_AIR || tnt::is_tnt(state) || !tnt::destructible(state) {
                continue;
            }
            if guard.set_block_state(target, BLOCK_STATE_AIR) {
                updates.push(target);
                if let Some(tables) = tables {
                    let neighbour =
                        |dx: i32, dy: i32, dz: i32| guard.block_state(target.offset((dx, dy, dz)));
                    let stacks = tables.drops(&BlockBreak {
                        state,
                        held_item: None,
                        explosion_radius: Some(radius),
                        by_entity: true,
                        neighbour: &neighbour,
                    });
                    for stack in stacks.into_iter().flatten() {
                        loot.push((target, stack));
                    }
                }
            }
        }
        for mob in guard.mobs_near(at, f64::from(radius) * 2.0) {
            let (mx, my, mz) = mob.center();
            let distance = ((mx - at.0).powi(2) + (my - at.1).powi(2) + (mz - at.2).powi(2)).sqrt();
            let exposure = guard.explosion_exposure(at, (mob.x, mob.y, mob.z));
            let damage = blast_damage(radius, distance, exposure);
            if damage > 0.0 {
                let mut hit = MobHit::new(damage, DamageKind::Explosion);
                hit.source = Some(at);
                if let Some(result) = guard.hurt_mob(mob.entity_id, hit) {
                    if result.full {
                        hurt.push(mob.entity_id);
                    }
                }
            }
        }
        for player in players.snapshot() {
            if !players.is_vulnerable(player.entity_id) {
                continue;
            }
            let distance = ((player.x - at.0).powi(2)
                + (player.y + 0.9 - at.1).powi(2)
                + (player.z - at.2).powi(2))
            .sqrt();
            if distance > f64::from(radius) * 2.0 {
                continue;
            }
            let exposure = guard.explosion_exposure(at, player.position());
            let damage = blast_damage(radius, distance, exposure);
            if damage > 0.0 {
                let mut hurt = PlayerDamage::new(
                    damage,
                    format!("{} voló por los aires por un creeper", player.name),
                )
                .with_kind(DamageKind::Explosion);
                hurt.attacker = Some(explosion.mob_id);
                hurt.source = Some(at);
                hurt.from_mob = true;
                players.enqueue_damage(player.entity_id, hurt);
            }
        }
    }
    send(
        broadcaster,
        encoder,
        &ClientboundPacket::Combat(CombatPacket::Explode {
            center: at,
            radius,
            block_count: updates.len() as i32,
        }),
    );
    for position in &updates {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate {
                position: *position,
                state: BLOCK_STATE_AIR,
            },
        );
    }
    for entity_id in hurt {
        damage_event(broadcaster, encoder, entity_id, DamageKind::Explosion, None);
    }
    // El botín de una explosión: cada pila en el centro de su casilla.
    for (target, stack) in loot {
        let at = (
            f64::from(target.x) + 0.5,
            f64::from(target.y) + 0.5,
            f64::from(target.z) + 0.5,
        );
        drop_item(world, players, broadcaster, encoder, at, stack);
    }
    if !updates.is_empty() {
        let mut seen = HashSet::new();
        let chunks: Vec<(i32, i32)> = updates
            .iter()
            .flat_map(|position| light_dependents(*position))
            .filter(|chunk| seen.insert(*chunk))
            .collect();
        let lights: Vec<_> = {
            let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
            guard.prefill_light(&chunks);
            chunks
                .into_iter()
                .map(|(x, z)| (x, z, guard.light_for_chunk(x, z)))
                .collect()
        };
        for (x, z, light) in lights {
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::LightUpdate { x, z, light },
            );
        }
    }
}

/// Anuncia lo que hicieron los proyectiles y deja el daño a los jugadores tocados.
fn publish_projectiles<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    players: &P,
    broadcaster: &B,
    encoder: &E,
    events: &ProjectileEvents,
    kind_of: &dyn Fn(i32) -> Option<MobKind>,
) {
    for projectile in &events.moved {
        sync_projectile(broadcaster, encoder, projectile);
    }
    for projectile in &events.stuck {
        sync_projectile(broadcaster, encoder, projectile);
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::Motion {
                entity_id: projectile.entity_id,
                velocity: (0.0, 0.0, 0.0),
            }),
        );
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::Sound {
                name: "minecraft:entity.arrow.hit",
                source: combat_packets::SoundSource::Neutral,
                position: projectile.position(),
                volume: 1.0,
                pitch: 1.1,
                seed: i64::from(projectile.entity_id),
            }),
        );
    }
    for hit in &events.player_hits {
        let Some(victim) = players.get(hit.player) else {
            continue;
        };
        let projectile = hit.projectile;
        let who = match projectile.shooter {
            Shooter::Player(id) => players
                .get(id)
                .map(|player| player.name)
                .unwrap_or_else(|| "alguien".into()),
            Shooter::Mob(id) => kind_of(id).map_or("una criatura", display_name).to_owned(),
            Shooter::Nobody => "una flecha".into(),
        };
        let kind = if projectile.kind == ProjectileKind::Arrow {
            DamageKind::Arrow
        } else {
            DamageKind::Thrown
        };
        let mut damage = PlayerDamage::new(
            hit.damage,
            format!("{} fue disparado por {}", victim.name, who),
        )
        .with_kind(kind);
        damage.attacker = projectile.shooter.entity_id();
        damage.from_mob = matches!(projectile.shooter, Shooter::Mob(_));
        let (vx, _, vz) = projectile.velocity;
        damage.source = Some((projectile.x - vx, projectile.y, projectile.z - vz));
        if projectile.punch > 0 {
            damage.extra_push = Some((
                crate::domain::combat::enchantments::knockback_power(projectile.punch),
                (-vx, -vz),
            ));
        }
        damage.ignite_ticks = projectile.ignite_ticks;
        players.enqueue_damage(hit.player, damage);
    }
    for hurt in &events.mob_hits {
        if hurt.full {
            damage_event(
                broadcaster,
                encoder,
                hurt.mob.entity_id,
                DamageKind::Arrow,
                None,
            );
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::Combat(CombatPacket::Motion {
                    entity_id: hurt.mob.entity_id,
                    velocity: hurt.mob.velocity,
                }),
            );
        } else if hurt.teleported {
            send(broadcaster, encoder, &mobs::sync_packet(&hurt.mob));
        }
    }
    for &(owner, to) in &events.pearls {
        let Some(player) = players.get(owner) else {
            continue;
        };
        let mut damage = PlayerDamage::new(
            ENDER_PEARL_DAMAGE,
            format!("{} cayó desde muy alto", player.name),
        )
        .with_kind(DamageKind::EnderPearl);
        damage.teleport = Some(to);
        players.enqueue_damage(owner, damage);
    }
    for chick in &events.chicks {
        announce_mob(broadcaster, encoder, chick);
    }
    for (entity_id, _) in &events.shattered {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::EntityEvent {
                entity_id: *entity_id,
                event: combat_packets::EVENT_PROJECTILE_HIT,
            }),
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

fn sync_projectile<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    projectile: &Projectile,
) {
    let (yaw, pitch) = projectile.rotation();
    send(
        broadcaster,
        encoder,
        &ClientboundPacket::SyncEntityPosition {
            entity_id: projectile.entity_id,
            x: projectile.x,
            y: projectile.y,
            z: projectile.z,
            yaw,
            pitch,
            on_ground: projectile.in_ground,
        },
    );
}

fn publish_orbs<B: Broadcaster, E: JsonEncoder>(broadcaster: &B, encoder: &E, events: &OrbEvents) {
    for orb in &events.moved {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SyncEntityPosition {
                entity_id: orb.entity_id,
                x: orb.x,
                y: orb.y,
                z: orb.z,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: false,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::players::InMemoryPlayers;
    use crate::domain::{ItemStack as Stack, PlayerSnapshot};
    use std::sync::mpsc::Receiver;

    struct Encoder;
    impl JsonEncoder for Encoder {
        fn status(&self, _status: &crate::domain::ServerStatus) -> String {
            String::new()
        }
        fn text_component(&self, text: &str) -> String {
            text.to_owned()
        }
    }

    #[derive(Default)]
    struct Counter(std::sync::atomic::AtomicUsize);
    impl Broadcaster for Counter {
        fn register(&self) -> (u64, Receiver<crate::ports::Outgoing>) {
            let (_tx, rx) = std::sync::mpsc::channel();
            (0, rx)
        }
        fn unregister(&self, _id: u64) {}
        fn broadcast(&self, _framed: Vec<u8>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        fn broadcast_except(&self, _exclude: u64, _framed: Vec<u8>) {}
    }

    #[test]
    fn the_damage_types_are_the_data_pack_folder_in_order() {
        let mut sorted = DAMAGE_TYPES.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, DAMAGE_TYPES.to_vec());
        let root = crate::adapters::data_pack::game_data_dir().map(|dir| dir.join("damage_type"));
        if let Some(entries) = root.and_then(|root| std::fs::read_dir(root).ok()) {
            let mut names: Vec<String> = entries
                .flatten()
                .map(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .trim_end_matches(".json")
                        .to_owned()
                })
                .collect();
            names.sort();
            assert_eq!(
                names,
                DAMAGE_TYPES
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(damage_type_index(DamageKind::Arrow), 0);
    }

    #[test]
    fn a_creeper_blast_hurts_less_with_distance() {
        assert_eq!(blast_damage(3.0, 0.0, 1.0), 43.0);
        assert!(blast_damage(3.0, 3.0, 1.0) < blast_damage(3.0, 1.0, 1.0));
        assert_eq!(blast_damage(3.0, 6.0, 1.0), 0.0);
        assert_eq!(blast_cells(BlockCoord::new(0, 0, 0), 1).len(), 7);
    }

    fn player(entity_id: i32, x: f64, y: f64, z: f64) -> PlayerSnapshot {
        PlayerSnapshot {
            entity_id,
            uuid: Uuid::from_u128(entity_id as u128),
            name: format!("p{entity_id}"),
            x,
            y,
            z,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: true,
            tracking_epoch: Some(0),
            held: Stack::empty(),
            offhand: Stack::empty(),
            armor: [Stack::empty(); 4],
        }
    }

    #[test]
    fn a_zombie_leaves_its_hit_in_the_players_mailbox() {
        let world = Mutex::new(WorldState::grass_flat());
        let surface = {
            let mut guard = world.lock().unwrap();
            guard.set_time(18_000);
            let surface = guard.column_at(0, 0).height + 1;
            guard.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 9_000);
            surface
        };
        let players = InMemoryPlayers::default();
        players.register(player(5, 1.0, f64::from(surface), 0.5));
        let broadcaster = Counter::default();
        for _ in 0..40 {
            tick(&world, &players, &broadcaster, &Encoder, Loot::default());
        }
        let damage = players.take_damage(5);
        assert!(!damage.is_empty(), "el zombi pegó");
        assert_eq!(damage[0].kind, DamageKind::MobAttack);
        assert!(damage[0].from_mob);
        assert!(damage[0].message.contains("zombi"));
        players.set_vulnerable(5, false);
        players.take_damage(5);
        for _ in 0..40 {
            tick(&world, &players, &broadcaster, &Encoder, Loot::default());
        }
        assert!(players.take_damage(5).is_empty(), "al creativo no le pega");
    }
}
