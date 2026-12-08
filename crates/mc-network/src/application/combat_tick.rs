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
        MobKind::Shulker => "un shulker",
        MobKind::Endermite => "un endermite",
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
    let (mob_events, projectile_events, orb_events, end_events) = {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        let mob_events = guard.step_creatures(&targets, || players.allocate_entity_id());
        let projectile_events = guard.step_projectiles(&targets, || players.allocate_entity_id());
        let orb_events = guard.step_orbs(&targets);
        let end_events = guard.step_end(&targets, || players.allocate_entity_id());
        (mob_events, projectile_events, orb_events, end_events)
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
    publish_mobs(world, players, here, broadcaster, encoder, &mob_events, loot);
    publish_projectiles(world, players, broadcaster, encoder, &projectile_events, &kind_of);
    publish_orbs(broadcaster, encoder, &orb_events);
    publish_end(world, players, broadcaster, encoder, &end_events);
}

/// Anuncia lo que hicieron las criaturas y reparte golpes, muertes y explosiones.
fn publish_mobs<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    here: &dyn Fn(i32) -> bool,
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
        explode(world, players, here, broadcaster, encoder, explosion, loot.blocks);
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
    for projectile in &events.spawned_projectiles {
        let (yaw, pitch) = projectile.rotation();
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::Spawn {
                entity_id: projectile.entity_id,
                uuid: Uuid::from_u128(0xB000_0000_0000_0000 | u128::from(projectile.entity_id as u32)),
                entity_type: projectile.kind.entity_type(),
                position: projectile.position(),
                velocity: projectile.velocity,
                yaw,
                pitch,
                data: projectile.shooter.entity_id().unwrap_or(0),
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
    let mob_drops = world
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .game_rules()
        .bool("mob_drops");
    if !mob_drops {
        return;
    }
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
include!("combat_tick/orb_packet_to_a_zombie_leaves_its.rs");
include!("combat_tick/end_publish.rs");
