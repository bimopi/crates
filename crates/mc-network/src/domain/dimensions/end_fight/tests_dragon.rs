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
    for _ in 0..80 {
        fight.tick(&[far], |_| 0, &mut allocate);
    }
    let dragon = fight.dragon.unwrap();
    let yaw = f64::from(dragon.yaw).to_radians();
    let along = (dragon.x - start.0) * yaw.sin() + (dragon.z - start.2) * -yaw.cos();
    assert!(along > 0.5, "avanzó {along} en la dirección de la cabeza");
}

#[test]
fn el_dragon_se_cura_con_cristal_cercano_y_puede_morir_con_cristales_vivos() {
    let mut fight = EndFight::default();
    fight.set_seed(1);
    let mut allocate = ids();
    fight.tick(&[player()], |_| 0, &mut allocate);
    let dragon = fight.dragon_id().unwrap();
    // Acercamos el dragón al primer cristal (≤32 bloques) para verificar la curación vanilla.
    let first_crystal = fight.crystals.iter().flatten().next().copied().unwrap();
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
    // `EnderDragon.java`: puede morir aunque queden cristales vivos.
    let eye = fight.dragon_anchor().unwrap();
    assert!(fight.hit(dragon + 1, eye, 300.0, |_| 0));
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
    assert!(fight.dragon_dead());
    let events = fight.tick(&[player()], &get, &mut allocate);
    assert_eq!(events.xp.map(|(_, _, _, points)| points), Some(12_000));
    assert!(events.blocks.iter().any(|&(_, state)| state == end_portal::END_PORTAL));
    assert!(events.blocks.iter().any(|&(cell, state)| {
        cell == BlockCoord::new(0, 68, 0) && block_state::is(state, "dragon_egg")
    }));
    assert!(events.blocks.iter().any(|&(_, state)| block_state::is(state, "end_gateway")));
    assert_eq!(fight.gateway_count(), 1);
    assert!(fight.exit_built());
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
    fight.restore_dead(true);
    let trip = fight.use_gateway(BlockCoord::new(96, 75, 0));
    assert_eq!(fight.gateway_count(), 1);
    assert!(trip.blocks.iter().any(|&(_, state)| block_state::is(state, "end_gateway")));
    let far = fight.use_gateway(BlockCoord::new(1_200, 60, 0));
    assert_eq!(fight.gateway_count(), 1);
    assert!(far.blocks.is_empty());
    assert!(far.exact_y);
}
