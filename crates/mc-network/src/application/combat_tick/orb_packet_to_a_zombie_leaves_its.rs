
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

/// La explosión de un creeper: rompe bloques (con su botín si `mob_griefing`), daña a jugadores
/// de su misma dimensión y a criaturas cercanas.
fn explode<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    here: &dyn Fn(i32) -> bool,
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
    let mut chained_tnt = Vec::new();
    let mut loot = Vec::new();
    let mut hurt = Vec::new();
    {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        let mob_griefing = guard.game_rules().bool("mob_griefing");
        let mob_decay = guard.game_rules().bool("mob_explosion_drop_decay");
        if mob_griefing {
            for target in blast_cells(cell, radius as i32) {
                let state = guard.block_state(target);
                if state == BLOCK_STATE_AIR {
                    continue;
                }
                if tnt::is_tnt(state) {
                    if guard.set_block_state(target, BLOCK_STATE_AIR) {
                        let entity_id = players.allocate_entity_id();
                        let fuse = tnt::chain_fuse(guard.block_random());
                        guard.prime(entity_id, target, fuse);
                        chained_tnt.push((entity_id, target));
                        updates.push(target);
                    }
                    continue;
                }
                if !tnt::destructible(state) {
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
                            explosion_radius: mob_decay.then_some(radius),
                            by_entity: true,
                            neighbour: &neighbour,
                        });
                        for stack in stacks.into_iter().flatten() {
                            loot.push((target, stack));
                        }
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
            if !here(player.entity_id) || !players.is_vulnerable(player.entity_id) {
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
    for (entity_id, position) in chained_tnt {
        send(broadcaster, encoder, &tnt::add_entity_packet(entity_id, position));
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
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    events: &ProjectileEvents,
    kind_of: &dyn Fn(i32) -> Option<MobKind>,
) {
    let pvp = world
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .game_rules()
        .bool("pvp");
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
        if !pvp
            && matches!(hit.projectile.shooter, Shooter::Player(shooter) if shooter != hit.player)
        {
            continue;
        }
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
        if projectile.kind == ProjectileKind::ShulkerBullet {
            damage.levitation_ticks = 200;
        }
        players.enqueue_damage(hit.player, damage);
    }
    for hurt in &events.mob_hits {
        if hurt.teleported {
            send(broadcaster, encoder, &mobs::sync_packet(&hurt.mob));
            if let Some(data) = mobs::data_packet(&hurt.mob) {
                send(broadcaster, encoder, &data);
            }
            let sound = if hurt.mob.kind == MobKind::Shulker {
                "minecraft:entity.shulker.teleport"
            } else {
                "minecraft:entity.enderman.teleport"
            };
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::Combat(CombatPacket::EntitySound {
                    name: sound,
                    source: combat_packets::SoundSource::Hostile,
                    entity_id: hurt.mob.entity_id,
                    volume: 1.0,
                    pitch: 1.0,
                    seed: 0,
                }),
            );
        }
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
        }
    }
    for mob in &events.spawned_mobs {
        announce_mob(broadcaster, encoder, mob);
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
    for &(owner, cell) in &events.pearl_gateways {
        let Some(player) = players.get(owner) else {
            continue;
        };
        let mut damage = PlayerDamage::new(
            ENDER_PEARL_DAMAGE,
            format!("{} cayó desde muy alto", player.name),
        )
        .with_kind(DamageKind::EnderPearl);
        damage.gateway = Some(cell);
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
    if !events.broken_blocks.is_empty() {
        let mut chunks_seen = HashSet::new();
        let mut chunks = Vec::new();
        for &(position, old_state) in &events.broken_blocks {
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::BlockUpdate {
                    position,
                    state: BLOCK_STATE_AIR,
                },
            );
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::Combat(CombatPacket::LevelEvent {
                    event: combat_packets::LEVEL_EVENT_BLOCK_BREAK,
                    position,
                    data: old_state,
                }),
            );
            if let Some(item_id) = mc_registry::domain::item_registry::item_id("chorus_flower") {
                drop_item(
                    world,
                    players,
                    broadcaster,
                    encoder,
                    (
                        f64::from(position.x) + 0.5,
                        f64::from(position.y) + 0.5,
                        f64::from(position.z) + 0.5,
                    ),
                    ItemStack::one(item_id),
                );
            }
            for chunk in light_dependents(position) {
                if chunks_seen.insert(chunk) {
                    chunks.push(chunk);
                }
            }
        }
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
    for &id in &events.firework_explosions {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::EntityEvent {
                entity_id: id,
                event: combat_packets::EVENT_FIREWORK_EXPLODE,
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
