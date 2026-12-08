#[test]
fn el_dragon_no_se_teletransporta_ni_rompe_sus_cristales() {
    let mut fight = EndFight::default();
    fight.set_seed(1);
    let mut allocate = ids();
    let spawned = fight.tick(&[player()], |_| 0, &mut allocate);
    assert!(matches!(
        spawned.boss.first(),
        Some(EndBoss::Add { progress: 1.0, .. })
    ));
    let mut previous = fight.dragon_anchor().unwrap();
    for _ in 0..80 {
        fight.tick(&[player()], |_| 0, &mut allocate);
        let now = fight.dragon_anchor().unwrap();
        let (dx, dy, dz) = (now.0 - previous.0, now.1 - previous.1, now.2 - previous.2);
        let step = (dx * dx + dy * dy + dz * dz).sqrt();
        assert!(step < 1.35, "el dragón avanzó {step} bloques en un tic");
        previous = now;
    }
    assert_eq!(fight.crystals_alive(), 10);
    assert!(!fight.dragon_dead());
}

fn ids() -> impl FnMut() -> i32 {
    let mut next = 1;
    move || {
        let id = next;
        next += 1;
        id
    }
}

fn player() -> EndPlayer {
    EndPlayer { id: 7, x: 0.5, y: 70.0, z: 0.5 }
}

#[test]
fn el_golpe_a_la_cabeza_baja_la_vida() {
    let mut fight = EndFight::default();
    fight.set_seed(1);
    let mut allocate = ids();
    fight.tick(&[player()], |_| 0, &mut allocate);
    let dragon = fight.dragon_id().unwrap();
    let eye = fight.dragon_anchor().unwrap();
    assert!(fight.contains(dragon + 1));
    assert!(fight.hit(dragon + 1, eye, 10.0, |_| 0));
    assert_eq!(fight.dragon_health(), Some(190.0));
    assert_eq!(fight.crystals_alive(), 10);
}

#[test]
fn el_dragon_avanza_hacia_donde_mira() {
    let mut fight = EndFight::default();
    fight.set_seed(1);
    let mut allocate = ids();
    let far = EndPlayer { id: 7, x: 80.0, y: 90.0, z: 0.5 };
    fight.tick(&[far], |_| 0, &mut allocate);
    let start = fight.dragon_anchor().unwrap();
    for _ in 0..35 {
        fight.tick(&[far], |_| 0, &mut allocate);
    }
    let dragon = fight.dragon.unwrap();
    let yaw = f64::from(dragon.yaw).to_radians();
    let vel_along = dragon.vx * yaw.sin() + dragon.vz * -yaw.cos();
    let disp_along = (dragon.x - start.0) * yaw.sin() + (dragon.z - start.2) * -yaw.cos();
    assert!(vel_along > 0.1, "velocidad {vel_along} en la dirección de la cabeza");
    assert!(disp_along > 0.5, "avanzó {disp_along} en la dirección de la cabeza");
}

#[test]
fn el_dragon_se_cura_con_cristal_cercano_y_puede_morir_con_cristales_vivos() {
    let mut fight = EndFight::default();
    fight.set_seed(1);
    let mut allocate = ids();
    fight.tick(&[player()], |_| 0, &mut allocate);
    let dragon = fight.dragon_id().unwrap();
    // Acercamos el dragón al primer cristal (≤32 bloques) para verificar la curación vanilla.
    let first_crystal = fight.crystals.first().copied().unwrap();
    fight.dragon.as_mut().unwrap().x = first_crystal.x;
    fight.dragon.as_mut().unwrap().y = first_crystal.y + 4.0;
    fight.dragon.as_mut().unwrap().z = first_crystal.z;
    let eye = fight.dragon_anchor().unwrap();
    // Golpe al ala/cuerpo (parte 3): 1/4 + min(d, 1) -> 20/4 + 1 = 6.
    assert!(fight.hit(dragon + 3, eye, 20.0, |_| 0));
    assert_eq!(fight.dragon_health(), Some(194.0));
    let before = fight.dragon_health().unwrap();
    for _ in 0..20 {
        fight.tick(&[player()], |_| 0, &mut allocate);
    }
    assert!(fight.dragon_health().unwrap() > before);
    // `EnderDragon.java`: puede morir aunque queden cristales vivos (entra en fase Dying).
    let eye = fight.dragon_anchor().unwrap();
    assert!(fight.hit(dragon + 1, eye, 300.0, |_| 0));
    for _ in 0..500 {
        if fight.dragon_dead() {
            break;
        }
        fight.tick(&[player()], |_| 0, &mut allocate);
    }
    assert!(fight.dragon_dead());
}

#[test]
fn sin_cristales_el_dragon_abre_la_salida() {
    let mut fight = EndFight::default();
    fight.set_seed(3);
    let mut allocate = ids();
    let spawned = fight.tick(&[player()], |_| 0, &mut allocate);
    let crystals: Vec<_> = spawned
        .spawn
        .iter()
        .filter(|body| body.entity_type == CRYSTAL_TYPE)
        .copied()
        .collect();
    assert_eq!(crystals.len(), 10);
    assert!(spawned.spawn.iter().any(|body| body.entity_type == DRAGON_TYPE));
    for crystal in crystals {
        assert!(fight.hit(crystal.entity_id, (crystal.x, crystal.y, crystal.z), 1.0, |_| 0));
    }
    assert_eq!(fight.crystals_alive(), 0);
    let dragon = fight.dragon_id().unwrap();
    let eye = fight.dragon_anchor().unwrap();
    let get = |cell: BlockCoord| {
        if cell.x == 0 && cell.z == 0 && (64..68).contains(&cell.y) {
            BEDROCK
        } else {
            0
        }
    };
    assert!(fight.hit(dragon, eye, 500.0, &get));
    let mut total_xp = 0;
    let mut blocks = Vec::new();
    let mut death_roar = false;
    for _ in 0..500 {
        let events = fight.tick(&[player()], &get, &mut allocate);
        if let Some((_, _, _, points)) = events.xp {
            total_xp += points;
        }
        blocks.extend(events.blocks);
        if events.global_level_events.iter().any(|&(ev, _, _)| ev == 1028) {
            death_roar = true;
        }
        if fight.dragon_dead() {
            break;
        }
    }
    assert!(fight.dragon_dead());
    assert!(death_roar, "debe sonar el rugido global 1028 al morir");
    assert!(total_xp >= 11_000 && total_xp <= 12_000, "xp={total_xp}");
    assert!(blocks.iter().any(|&(_, state)| state == end_portal::END_PORTAL));
    assert!(blocks.iter().any(|&(cell, state)| {
        cell == BlockCoord::new(0, 68, 0) && block_state::is(state, "dragon_egg")
    }));
    assert!(blocks.iter().any(|&(_, state)| block_state::is(state, "end_gateway")));
    assert_eq!(fight.gateway_count(), 1);
    assert!(fight.exit_built());
    assert!(fight.previously_killed());
}

#[test]
fn cuatro_cristales_en_el_podio_reinvocan_al_dragon_sin_huevo_extra() {
    let mut fight = EndFight::default();
    fight.set_seed(3);
    fight.restore_dead(true);
    fight.restore_previously_killed(true);
    fight.restore_exit(true);
    fight.restore_gateways(1);
    let mut allocate = ids();
    let get = |cell: BlockCoord| {
        if cell.x == 0 && cell.z == 0 && (64..68).contains(&cell.y) {
            BEDROCK
        } else {
            0
        }
    };
    for (dx, dz) in [(0, -3), (0, 3), (-3, 0), (3, 0)] {
        fight.place_crystal(f64::from(dx) + 0.5, 65.0, f64::from(dz) + 0.5, &get, &mut allocate);
    }
    assert!(fight.respawn.is_some(), "4 cristales deben iniciar la re-invocación");
    for _ in 0..650 {
        fight.tick(&[player()], &get, &mut allocate);
        if !fight.dragon_dead() {
            break;
        }
    }
    assert!(!fight.dragon_dead(), "el nuevo dragón debe haber nacido");
    assert_eq!(fight.crystals_alive(), 10);
    // Al matar al segundo dragón, da ~500 XP y no vuelve a poner huevo.
    let dragon = fight.dragon_id().unwrap();
    let eye = fight.dragon_anchor().unwrap();
    assert!(fight.hit(dragon + 1, eye, 500.0, &get));
    let mut total_xp = 0;
    let mut blocks = Vec::new();
    for _ in 0..500 {
        let events = fight.tick(&[player()], &get, &mut allocate);
        if let Some((_, _, _, points)) = events.xp {
            total_xp += points;
        }
        blocks.extend(events.blocks);
        if fight.dragon_dead() {
            break;
        }
    }
    assert!(fight.dragon_dead());
    assert!((450..=550).contains(&total_xp), "segunda muerte da ~500 XP: {total_xp}");
    assert!(!blocks.iter().any(|&(_, state)| block_state::is(state, "dragon_egg")));
}

#[test]
fn embotellar_aliento_encoge_la_nube() {
    let mut fight = EndFight::default();
    let mut allocate = ids();
    let mut events = EndEvents::default();
    fight.spawn_cloud(0.5, 64.0, 0.5, 3.0, 0.0, 20, 200, 3.0, &mut allocate, &mut events);
    assert!(fight.collect_breath(0.5, 64.0, 0.5).is_some());
    assert!(fight.collect_breath(20.0, 64.0, 20.0).is_none());
}

#[test]
fn dragon_cooldown_y_alas_y_bolas_de_fuego_vanilla() {
    let mut fight = EndFight::default();
    fight.set_seed(5);
    let mut allocate = ids();
    fight.tick(&[player()], |_| 0, &mut allocate);
    let dragon = fight.dragon.unwrap();
    let d_id = dragon.id;

    // 1. Invulnerabilidad tras golpe: un segundo golpe menor en los 10 tics siguientes se rechaza; uno mayor solo aplica el exceso.
    let eye = fight.dragon_anchor().unwrap();
    assert!(fight.hit(d_id + 1, eye, 10.0, |_| 0));
    assert_eq!(fight.dragon_health(), Some(190.0));
    assert!(!fight.hit(d_id + 1, eye, 8.0, |_| 0));
    assert!(fight.hit(d_id + 1, eye, 15.0, |_| 0));
    assert_eq!(fight.dragon_health(), Some(185.0));

    // 2. Hitbox real de partes: punto en la cabeza vs cola distinguen parte cabeza (d_id+1) vs ala/cola (>=d_id+3).
    let d = fight.dragon.unwrap();
    let head = d.parts[0];
    let tail = d.parts[5];
    assert_eq!(fight.dragon_at(head.x, head.y + 0.5, head.z), Some(d_id + 1));
    assert_eq!(fight.dragon_at(tail.x, tail.y + 0.5, tail.z), Some(d_id + 6));

    // 3. Mientras hurt_time > 0 no aplica contacto; tras pasar hurt_time, el ala empuja y daña.
    let wing_hurt = fight.dragon.unwrap().parts[6];
    let ev_immune = fight.tick(
        &[EndPlayer { id: 77, x: wing_hurt.x, y: wing_hurt.y, z: wing_hurt.z }],
        |_| 0,
        &mut allocate,
    );
    assert!(ev_immune.push.is_empty() && ev_immune.damage.is_empty());

    for _ in 0..10 {
        fight.tick(&[player()], |_| 0, &mut allocate);
    }
    let wing = fight.dragon.unwrap().parts[6];
    let near_wing = EndPlayer {
        id: 77,
        x: wing.x,
        y: wing.y,
        z: wing.z,
    };
    let ev = fight.tick(&[near_wing], |_| 0, &mut allocate);
    assert!(ev.push.iter().any(|p| p.player_id == 77 && (p.vx * p.vx + p.vz * p.vz).sqrt() > 3.5));
    assert!(ev.damage.iter().any(|h| h.player_id == 77 && h.amount == 5.0));

    // 4. Bola de fuego: no se rompe con puñetazo, acelera con ax/ay/az, emite LevelEvent 2006 y nube al chocar.
    let mut events = EndEvents::default();
    let far_p = EndPlayer { id: 88, x: 20.0, y: 70.0, z: 20.0 };
    fight.shoot(far_p, &mut allocate, &mut events);
    assert_eq!(fight.fireballs.len(), 1);
    let fb_id = fight.fireballs[0].id;
    assert_eq!(events.spawn[0].data, d_id);
    assert!(!fight.hit(fb_id, (fight.fireballs[0].x, fight.fireballs[0].y, fight.fireballs[0].z), 1.0, |_| 0));
    assert_eq!(fight.fireballs.len(), 1);

    // Al tocar suelo (y <= 70 sólido), la bola estalla con LevelEvent 2006 y genera una nube de aliento.
    let solid = |cell: BlockCoord| if cell.y <= 70 { BEDROCK } else { 0 };
    let mut burst = false;
    for _ in 0..120 {
        let ev = fight.tick(&[far_p], solid, &mut allocate);
        if ev.level_events.iter().any(|&(id, _, _)| id == 2006) {
            burst = true;
            break;
        }
    }
    assert!(burst, "la bola de fuego debe emitir LevelEvent 2006 al impactar");
    assert!(!fight.clouds.is_empty(), "debe quedar la nube de aliento");

    // 5. Salir de Flaming elimina la nube temporal de aliento sentado.
    fight.set_phase(PHASE_FLAMING, None);
    let mut flame_ev = EndEvents::default();
    fight.phase_time = 10;
    let _ = fight.tick_flaming(&|_| 0, &mut allocate, &mut flame_ev);
    assert!(fight.flame_cloud_id.is_some());
    let mut clear_ev = EndEvents::default();
    fight.set_phase(PHASE_TAKEOFF, Some(&mut clear_ev));
    assert!(fight.flame_cloud_id.is_none());
    assert!(!clear_ev.remove.is_empty());
}

#[test]
fn la_puerta_lejana_vuelve_y_la_cercana_sale_a_las_islas() {
    let back = EndFight::gateway_destination(BlockCoord::new(1_024, 70, 0));
    assert!((back.0 - (f64::from(END_SPAWN.x) + 0.5)).abs() < 0.01);
    assert!((back.1 - f64::from(END_SPAWN.y)).abs() < 0.01);
    assert!(back.3);
    let out = EndFight::gateway_destination(BlockCoord::new(96, 75, 0));
    let distance = (out.0 * out.0 + out.2 * out.2).sqrt();
    assert!((distance - 1_024.0).abs() < 2.0);
    assert!(!out.3);
    let mut fight = EndFight::default();
    fight.set_seed(42);
    // El orden de los 20 gateways está barajado con LegacyRandom(seed).
    let g0 = rim_center(42, 0);
    let g1 = rim_center(42, 1);
    assert_ne!(g0, g1);
    assert_eq!(g0, rim_center(42, 0));
    fight.set_gateway_config(g0, BlockCoord::new(1024, 80, 0), false);
    let trip = fight.use_gateway(g0);
    assert!((trip.x - 1024.5).abs() < 0.01);
    assert_eq!(trip.y, 80.0);
    assert!(fight.trigger_gateway_cooldown(g0));
    assert!(!fight.trigger_gateway_cooldown(g0));

    let island = place_end_island_blocks(BlockCoord::new(1024, 75, 0));
    assert!(island.contains(&(BlockCoord::new(1024, 75, 0), block_state::default_state("end_stone"))));
}

#[test]
fn shulker_opens_shoots_bullet_and_deflects_arrows_when_closed() {
    use crate::domain::combat::damage::DamageKind;
    use crate::domain::mobs::{MobKind, MobTarget};
    use crate::domain::projectiles::ProjectileKind;
    use crate::domain::world_state::{MobHit, WorldState};

    let mut world = WorldState::flat();
    let pos = BlockCoord::new(0, 64, 0);
    let mut allocate = ids();
    let shulker = world.summon_city_shulker(pos, allocate());
    assert_eq!(shulker.kind, MobKind::Shulker);
    assert_eq!(shulker.shulker_peek, 0);

    // Concha cerrada: flechas no hacen daño y el shulker intenta teletransportarse.
    let arrow_hit = MobHit::new(6.0, DamageKind::Arrow);
    let hurt_closed = world.hurt_mob(shulker.entity_id, arrow_hit).unwrap();
    assert_eq!(hurt_closed.dealt, 0.0);

    // Con jugador cerca, se abre y dispara una ShulkerBullet.
    let target = vec![MobTarget {
        entity_id: 77,
        x: 6.5,
        y: 64.0,
        z: 0.5,
        yaw: 0.0,
        pitch: 0.0,
        vulnerable: true,
    }];
    let mut fired = false;
    for _ in 0..25 {
        let ev = world.step_creatures(&target, &mut allocate);
        if ev
            .spawned_projectiles
            .iter()
            .any(|p| p.kind == ProjectileKind::ShulkerBullet)
        {
            fired = true;
            break;
        }
    }
    assert!(fired, "el shulker debe abrirse y disparar una ShulkerBullet");

    // El jugador puede destruir una ShulkerBullet a golpes en vuelo.
    let bullet = world
        .projectiles()
        .iter()
        .find(|p| p.kind == ProjectileKind::ShulkerBullet)
        .copied()
        .expect("bala en vuelo");
    assert!(world
        .hit_shulker_bullet(bullet.entity_id, (bullet.x, bullet.y, bullet.z), 4.0)
        .is_some());
    assert!(world.projectiles().is_empty());

    // Al perder la cara inferior, busca otra cara sólida adyacente antes de teletransportarse.
    world.restore_block_state(pos.offset((1, 0, 0)), 1);
    world.restore_block_state(pos.offset((0, -1, 0)), 0);
    let _ = world.step_creatures(&[], &mut allocate);
    let updated = world.mob(shulker.entity_id).unwrap();
    assert_eq!(
        (updated.x.floor() as i32, updated.y.floor() as i32, updated.z.floor() as i32),
        (pos.x, pos.y, pos.z)
    );
    assert_eq!(updated.shulker_face, 5);
}

#[test]
fn dragon_egg_teleports_and_arrow_breaks_chorus_flower() {
    use crate::domain::mobs::MobTarget;
    use crate::domain::projectiles::{Projectile, ProjectileKind, Shooter};
    use crate::domain::world_state::WorldState;

    let mut world = WorldState::flat();
    let egg = block_state::default_state("dragon_egg");
    let origin = BlockCoord::new(0, 64, 0);
    world.set_block_state(origin, egg);
    let moved = world.teleport_dragon_egg(origin);
    let (dest, state, _) = moved.expect("huevo teletransportado");
    assert_eq!(state, egg);
    assert_ne!(dest, origin);
    assert_eq!(world.block_state(origin), 0);
    assert_eq!(world.block_state(dest), egg);

    // Teletransporte de fruta chorus encuentra suelo firme sin flotar.
    let chorus = world.find_chorus_teleport((0.5, 64.0, 0.5));
    assert!(chorus.is_some());

    // Flecha rompe chorus_flower.
    let flower_pos = BlockCoord::new(3, 65, 3);
    let flower = block_state::default_state("chorus_flower");
    world.set_block_state(flower_pos, flower);
    world.spawn_projectile(Projectile::new(
        900,
        ProjectileKind::Arrow,
        Shooter::Nobody,
        (2.5, 65.5, 3.5),
        (1.0, 0.0, 0.0),
    ));
    let pev = world.step_projectiles(&[] as &[MobTarget], || 901);
    assert!(pev.broken_blocks.contains(&(flower_pos, flower)));
    assert_eq!(world.block_state(flower_pos), 0);
}

#[test]
fn endermite_pearl_spawn_enderman_aggro_and_water_teleport() {
    use crate::domain::fluid;
    use crate::domain::mobs::{Mob, MobKind, MobTarget};
    use crate::domain::projectiles::{Projectile, ProjectileKind, Shooter};
    use crate::domain::world_state::WorldState;

    // La perla puede generar un Endermite (5 % de probabilidad).
    let mut world = WorldState::flat();
    let mut spawned = false;
    let mut next_id = 1000;
    for _ in 0..200 {
        world.spawn_projectile(Projectile::new(
            next_id,
            ProjectileKind::EnderPearl,
            Shooter::Player(1),
            (0.5, 64.5, 0.5),
            (0.0, -1.0, 0.0),
        ));
        next_id += 1;
        let pev = world.step_projectiles(&[] as &[MobTarget], || {
            next_id += 1;
            next_id - 1
        });
        if pev.spawned_mobs.iter().any(|m| m.kind == MobKind::Endermite) {
            spawned = true;
            break;
        }
    }
    assert!(spawned, "ender pearl should spawn an endermite within 200 throws");

    // Un enderman ataca a un endermite cercano cuando no persigue jugadores.
    let mut arena = WorldState::flat();
    let enderman = Mob::new(10, MobKind::Enderman, 0.5, 64.0, 0.5);
    let mite = Mob::new(11, MobKind::Endermite, 1.5, 64.0, 0.5);
    arena.restore_mob(enderman);
    arena.restore_mob(mite);
    let mev = arena.step_creatures(&[MobTarget::bystander(0.5, 0.5)], || 12);
    assert!(
        mev.hurt.iter().any(|&(id, _)| id == 11),
        "enderman should attack nearby endermite: {:?}",
        mev.hurt
    );

    // El enderman sufre daño por agua y se teletransporta.
    let mut wet = WorldState::flat();
    let mut e = Mob::new(20, MobKind::Enderman, 0.5, 64.0, 0.5);
    e.provoked_by = Some(1);
    wet.set_block_state(BlockCoord::new(0, 64, 0), fluid::WATER);
    wet.restore_mob(e);
    let wev = wet.step_creatures(&[MobTarget::bystander(0.5, 0.5)], || 21);
    let moved_e = wet.mob(20).unwrap();
    assert!(moved_e.health < 40.0, "enderman takes water damage");
    assert!(moved_e.provoked_by.is_none(), "enderman clears aggro in water");
    assert!(
        wev.sounds
            .iter()
            .any(|(id, name, _)| *id == 20 && *name == "minecraft:entity.enderman.teleport")
    );
}
