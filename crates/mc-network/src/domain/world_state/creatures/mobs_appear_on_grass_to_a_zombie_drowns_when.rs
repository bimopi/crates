
#[cfg(test)]
mod creature_tests {
    use super::*;

    #[test]
    fn mobs_appear_on_grass_near_a_player_and_leave_when_it_goes_away() {
        let mut world = WorldState::grass_flat();
        let mut next_id = 0;
        let player = [(0.0, 0.0)];
        let mut added = 0;
        for _ in 0..6000 {
            added += world
                .step_mobs(&player, || {
                    next_id += 1;
                    next_id
                })
                .added
                .len();
        }
        let mobs = world.mobs();
        assert!(added > 0, "ningún spawn en 6000 tics");
        for mob in &mobs {
            let column = world.column_at(mob.x.floor() as i32, mob.z.floor() as i32);
            assert!(column.biome.grassy(), "{:?}", column.biome);
            let distance = mob.x.hypot(mob.z);
            assert!(distance <= mobs::DESPAWN_DISTANCE, "criatura a {distance:.1}");
        }

        let far = [(10_000.0, 10_000.0)];
        let removed = world
            .step_mobs(&far, || {
                next_id += 1;
                next_id
            })
            .removed
            .len();
        assert_eq!(removed, mobs.len());
    }

    #[test]
    fn summoned_mobs_stay_put_and_are_counted_per_chunk() {
        let mut world = WorldState::grass_flat();
        let surface = world.column_at(0, 0).height + 1;
        let mut next_id = 100;
        for _ in 0..5 {
            next_id += 1;
            let mob = world.summon_mob(MobKind::Cow, BlockCoord::new(0, surface, 0), next_id);
            assert_eq!(mob.y, f64::from(surface));
        }
        next_id += 1;
        world.summon_mob(MobKind::Pig, BlockCoord::new(40, surface, 40), next_id);

        let before = world.mob_stats();
        assert_eq!(before.total, 6);
        assert_eq!(before.persistent, 6);
        assert_eq!(before.busiest_chunk, Some(((0, 0), 5)));

        // Lejos de cualquier jugador, las de huevo se quedan.
        let far = [(10_000.0, 10_000.0)];
        world.step_mobs(&far, || {
            next_id += 1;
            next_id
        });
        assert_eq!(world.mob_stats().persistent, 6);

        let total = world.mob_stats().total;
        let removed = world.clear_mobs();
        assert_eq!(removed.len(), total);
        assert_eq!(world.mob_stats().total, 0);
    }

    #[test]
    fn a_summoned_mob_falls_to_the_first_solid_block_below() {
        let mut world = WorldState::grass_flat();
        let surface = world.column_at(0, 0).height;
        let mob = world.summon_mob(MobKind::Sheep, BlockCoord::new(0, surface + 6, 0), 7);
        assert_eq!(mob.y, f64::from(surface + 1));
    }

    #[test]
    #[ignore]
    fn a_tick_with_a_full_load_of_mobs_is_cheap() {
        let mut world = WorldState::grass_flat();
        let mut next_id = 0;
        let players = [(0.0, 0.0), (30.0, 12.0)];
        let mut ids = || {
            next_id += 1;
            next_id
        };
        for _ in 0..6000 {
            world.step_mobs(&players, &mut ids);
        }
        let started = std::time::Instant::now();
        for _ in 0..1000 {
            world.step_mobs(&players, &mut ids);
        }
        let micros = started.elapsed().as_secs_f64() * 1e6 / 1000.0;
        println!("TICK_MOBS criaturas={} us_por_tic={micros:.1}", world.mobs().len());
    }

    #[test]
    fn walking_mobs_stay_on_the_ground_they_stand_on() {
        let mut world = WorldState::grass_flat();
        let mut next_id = 0;
        let player = [(0.0, 0.0)];
        for _ in 0..20_000 {
            world.step_mobs(&player, || {
                next_id += 1;
                next_id
            });
        }
        for mob in world.mobs() {
            let column = world.column_at(mob.x.floor() as i32, mob.z.floor() as i32);
            assert!(column.biome.grassy(), "{:?}", column.biome);
            assert_eq!(mob.y, terrain::standing_y(column));
        }
    }

    fn survivor(id: i32, x: f64, y: f64, z: f64) -> MobTarget {
        MobTarget {
            entity_id: id,
            x,
            y,
            z,
            yaw: 0.0,
            pitch: 0.0,
            vulnerable: true,
        }
    }

    #[test]
    fn a_zombie_walks_to_a_player_and_hits_it() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 500);
        let player = survivor(1, 6.5, f64::from(surface), 0.5);
        let mut attacks = Vec::new();
        let mut next = 1000;
        for _ in 0..200 {
            let events = world.step_creatures(&[player], || {
                next += 1;
                next
            });
            attacks.extend(events.attacks);
        }
        assert!(!attacks.is_empty(), "el zombi llegó y pegó");
        assert!(attacks.iter().all(|attack| attack.target == 1 && attack.mob_id == zombie.entity_id));
        assert_eq!(attacks[0].damage, 3.0);
        // Un golpe por segundo como mucho.
        assert!(attacks.len() <= 10);
    }

    #[test]
    fn a_creeper_next_to_a_player_explodes() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        world.summon_mob(MobKind::Creeper, BlockCoord::new(0, surface, 0), 600);
        let player = survivor(1, 2.0, f64::from(surface), 0.5);
        let mut exploded = Vec::new();
        for _ in 0..60 {
            exploded.extend(world.step_creatures(&[player], || 9).explosions);
        }
        assert_eq!(exploded.len(), 1);
        assert_eq!(exploded[0].radius, 3.0);
        assert!(world.mob(600).is_none());
    }

    #[test]
    fn a_skeleton_shoots_arrows_at_a_player_in_range() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        world.summon_mob(MobKind::Skeleton, BlockCoord::new(0, surface, 0), 700);
        let player = survivor(1, 10.5, f64::from(surface), 0.5);
        let mut next = 2000;
        for _ in 0..50 {
            world.step_creatures(&[player], || {
                next += 1;
                next
            });
        }
        assert!(!world.projectiles().is_empty(), "disparó");
        let arrow = world.projectiles()[0];
        assert_eq!(arrow.shooter, Shooter::Mob(700));
        assert!(!arrow.pickup);
    }

    #[test]
    fn creative_players_are_ignored_and_monsters_leave_in_peaceful() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 800);
        let mut creative = survivor(1, 1.0, f64::from(surface), 0.5);
        creative.vulnerable = false;
        let events = world.step_creatures(&[creative], || 9);
        assert!(events.attacks.is_empty());
        assert_eq!(world.mob(800).unwrap().target, None);
        // Los de huevo son persistentes: en pacífico solo se van los naturales.
        let natural = Mob::new(801, MobKind::Zombie, 0.5, f64::from(surface), 3.5);
        world.mobs.push(natural);
        world.set_difficulty(0);
        let events = world.step_creatures(&[creative], || 9);
        assert!(events.removed.contains(&801));
    }

    #[test]
    fn two_fed_cows_have_a_calf_that_grows_up() {
        let mut world = WorldState::grass_flat();
        let surface = world.column_at(0, 0).height + 1;
        let wheat = mc_registry::domain::item_registry::item_id("wheat").unwrap();
        let a = world.summon_mob(MobKind::Cow, BlockCoord::new(0, surface, 0), 900);
        let b = world.summon_mob(MobKind::Cow, BlockCoord::new(1, surface, 0), 901);
        assert!(world.feed_mob(a.entity_id, wheat).unwrap().1);
        assert!(world.feed_mob(b.entity_id, wheat).unwrap().1);
        assert!(world.feed_mob(b.entity_id, wheat).is_none(), "ya está enamorada");
        let mut next = 3000;
        let events = world.step_creatures(&[], || {
            next += 1;
            next
        });
        let calf = events.added.iter().find(|mob| mob.is_baby()).copied().expect("nació una cría");
        assert_eq!(events.experience.len(), 1);
        assert_eq!(world.mob(a.entity_id).unwrap().age, mobs::BREED_COOLDOWN);
        for _ in 0..24_000 {
            world.step_creatures(&[], || 1);
        }
        assert!(!world.mob(calf.entity_id).unwrap().is_baby());
    }

    #[test]
    fn a_killed_mob_dies_in_twenty_ticks_and_reports_its_killer() {
        let mut world = WorldState::grass_flat();
        let surface = world.column_at(0, 0).height + 1;
        let pig = world.summon_mob(MobKind::Pig, BlockCoord::new(0, surface, 0), 950);
        let mut hit = MobHit::new(50.0, DamageKind::PlayerAttack);
        hit.player = Some(4);
        assert!(world.hurt_mob(pig.entity_id, hit).unwrap().died);
        let events = world.step_creatures(&[], || 1);
        assert_eq!(events.deaths.len(), 1);
        assert_eq!(events.deaths[0].killer, Some(4));
        let mut removed = false;
        for _ in 0..25 {
            removed |= world.step_creatures(&[], || 1).removed.contains(&950);
        }
        assert!(removed);
    }

    #[test]
    fn monsters_spawn_in_the_dark_at_night() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let player = survivor(1, 0.5, f64::from(surface), 0.5);
        let mut next = 0;
        let mut spawned = 0;
        for _ in 0..4000 {
            spawned += world
                .step_creatures(&[player], || {
                    next += 1;
                    next
                })
                .added
                .iter()
                .filter(|mob| mob.kind.is_monster())
                .count();
        }
        assert!(spawned > 0, "de noche salen monstruos");
        let mut day = WorldState::grass_flat();
        day.set_time(6_000);
        let mut spawned = 0;
        for _ in 0..4000 {
            spawned += day
                .step_creatures(&[player], || 1)
                .added
                .iter()
                .filter(|mob| mob.kind.is_monster())
                .count();
        }
        assert_eq!(spawned, 0, "a pleno sol en la superficie no");
    }

    #[test]
    fn a_zombie_walks_around_a_wall() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 510);
        for z in -2..=2 {
            world.set_block_state(BlockCoord::new(2, surface, z), BLOCK_STATE_STONE);
            world.set_block_state(BlockCoord::new(2, surface + 1, z), BLOCK_STATE_STONE);
        }
        let player = survivor(1, 6.5, f64::from(surface), 0.5);
        let mut next = 4000;
        for _ in 0..200 {
            world.step_creatures(&[player], || {
                next += 1;
                next
            });
        }
        let moved = world.mob(zombie.entity_id).unwrap();
        assert!(
            moved.x > 3.0 || moved.z.abs() > 2.0,
            "se quedó contra el muro en ({:.2}, {:.2})",
            moved.x,
            moved.z
        );
    }

    #[test]
    fn a_zombie_takes_fall_damage_from_a_pit() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 520);
        world
            .mobs
            .iter_mut()
            .find(|mob| mob.entity_id == zombie.entity_id)
            .unwrap()
            .idle_ticks = 10_000;
        for x in -4..=4 {
            for z in -4..=4 {
                for y in (surface - 9)..surface {
                    world.set_block_state(BlockCoord::new(x, y, z), BLOCK_STATE_AIR);
                }
            }
        }
        for _ in 0..80 {
            world.step_creatures(&[], || 1);
        }
        let fallen = world.mob(zombie.entity_id).unwrap();
        assert!(fallen.y < f64::from(surface) - 4.0, "no cayó: y={}", fallen.y);
        assert!(fallen.health < 20.0, "salud {}", fallen.health);
    }

    #[test]
    fn a_zombie_drowns_when_its_head_stays_underwater() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 530);
        world
            .mobs
            .iter_mut()
            .find(|mob| mob.entity_id == zombie.entity_id)
            .unwrap()
            .idle_ticks = 10_000;
        world.set_block_state(BlockCoord::new(0, surface, 0), fluid::WATER);
        world.set_block_state(BlockCoord::new(0, surface + 1, 0), fluid::WATER);
        world.set_block_state(BlockCoord::new(0, surface + 2, 0), BLOCK_STATE_STONE);
        let mut drowned = 0;
        for _ in 0..320 {
            drowned += world
                .step_creatures(&[], || 1)
                .hurt
                .iter()
                .filter(|(_, kind)| *kind == DamageKind::Drown)
                .count();
        }
        let mob = world.mob(zombie.entity_id).unwrap();
        assert_eq!(drowned, 1);
        assert_eq!(mob.health, 18.0);
    }
}
