
    /// Tierra, estado por defecto de 26.3.
    const DIRT: i32 = 10;

    fn uuid(n: u32) -> Uuid {
        Uuid::from_u128(u128::from(n))
    }

    fn revealed(world: &mut WorldState, entity_id: i32, x: f64, y: f64, z: f64, stack: ItemStack) {
        world.spawn_drop(GroundDrop::new(
            entity_id,
            uuid(entity_id as u32),
            x,
            y,
            z,
            stack,
        ));
        world.reveal_drop(entity_id);
    }

    #[test]
    fn a_cell_changes_the_light_of_at_most_four_chunks() {
        // Con `LIGHT_PAD` de 8 cada celda está cerca de un borde por eje: 2 chunks por
        // eje como mucho, 4 en total (antes siempre se rehacían y mandaban 9).
        for x in -20..20 {
            for z in -20..20 {
                let chunks = light_dependents(BlockCoord::new(x, 70, z));
                assert!((1..=4).contains(&chunks.len()));
                assert!(chunks.contains(&(x.div_euclid(16), z.div_euclid(16))));
            }
        }
        let mut edge = light_dependents(BlockCoord::new(15, 70, 3));
        edge.sort();
        assert_eq!(edge, vec![(0, -1), (0, 0), (1, -1), (1, 0)]);
        // En una esquina, a los cuatro que la comparten.
        let mut corner = light_dependents(BlockCoord::new(-16, 70, 0));
        corner.sort();
        assert_eq!(corner, vec![(-2, -1), (-2, 0), (-1, -1), (-1, 0)]);
        // Cada chunk devuelto cubre la celda en su rejilla de luz.
        for x in -40..40 {
            for chunk in light_dependents(BlockCoord::new(x, 70, 8)) {
                let low = chunk.0 * 16 - light::LIGHT_PAD;
                assert!((low..=low + 15 + 2 * light::LIGHT_PAD).contains(&x));
            }
        }
    }

    #[test]
    fn far_untouched_terrain_is_freed_and_edited_or_near_terrain_is_kept() {
        let mut world = WorldState::flat();
        let before = world.terrain_chunks();
        assert!(before > 4);
        // Un chunk con ediciones lejos de todos: se conserva él y sus vecinos.
        world.set_block_state(BlockCoord::new(0, 90, 0), BLOCK_STATE_STONE);
        // Por debajo del tope no se libera nada.
        assert_eq!(
            world.evict_far_terrain(&[(1000.0, 1000.0)], 2, Duration::ZERO, before),
            0
        );
        let freed = world.evict_far_terrain(&[(1000.0, 1000.0)], 2, Duration::ZERO, 0);
        assert!(freed > 0);
        assert!(world.has_terrain(0, 0));
        assert!(world.has_terrain(1, 1));
        assert_eq!(world.terrain_chunks(), before - freed);
        // Con un jugador cerca no se libera nada más.
        let freed = world.evict_far_terrain(&[(0.0, 0.0)], 10, Duration::ZERO, 0);
        assert_eq!(freed, 0);
    }

    #[test]
    fn a_cell_put_back_to_its_terrain_is_forgotten() {
        let mut world = WorldState::flat();
        let cell = BlockCoord::new(3, 90, 3);
        let original = world.block_state(cell);
        assert!(world.set_block_state(cell, BLOCK_STATE_STONE));
        assert!(world.chunk_is_edited(0, 0));
        assert!(world.set_block_state(cell, original));
        assert!(
            !world.chunk_is_edited(0, 0),
            "el chunk vuelve a ser terreno puro"
        );
        assert_eq!(world.overrides().count(), 0);
        assert_eq!(world.block_state(cell), original);
    }

    #[test]
    fn the_clock_advances_without_forcing_a_save() {
        // Antes cada tic marcaba el mundo y el archivo entero se reescribía cada 2 s.
        let mut world = WorldState::flat();
        assert!(!world.take_dirty());
        world.advance_time(20);
        assert_eq!(world.time(), 20);
        assert!(!world.take_dirty());
        // La hora viaja con el siguiente guardado real.
        world.set_block_state(BlockCoord::new(0, 90, 0), BLOCK_STATE_STONE);
        assert!(world.take_dirty());
        assert!(crate::adapters::world_file::render(&world).starts_with(
            "@time 20
"
        ));
    }

    #[test]
    fn the_weather_advances_when_its_timer_runs_out() {
        let mut world = WorldState::flat();
        let before = world.weather();
        let remaining = world.weather_remaining();
        assert!(remaining > 0);
        for _ in 0..remaining - 1 {
            assert_eq!(world.tick_weather(), None);
        }
        assert!(!world.take_dirty());
        let next = world.tick_weather().expect("el clima cambia al agotarse");
        assert_ne!(next, before);
        assert!(world.take_dirty());
        assert!(world.weather_remaining() > 0);
    }

    #[test]
    fn repeating_a_block_does_not_mark_the_world_dirty() {
        let mut world = WorldState::flat();
        assert!(!world.set_block_state(BlockCoord::new(0, 64, 0), 0));
        assert!(world.set_block_state(BlockCoord::new(0, 63, 0), 0));
        assert!(world.take_dirty());
        assert!(!world.set_block_state(BlockCoord::new(0, 63, 0), 0));
        assert!(!world.take_dirty());
    }

    #[test]
    fn unsupported_torches_break_and_report_their_item() {
        let mut world = WorldState::flat();
        let torch = BlockCoord::new(4, 80, 4);
        let support = torch.offset((0, -1, 0));
        world.set_block_state(support, BLOCK_STATE_STONE);
        world.set_block_state(torch, 4926);
        assert!(world.step_neighbor_updates().is_empty());

        world.set_block_state(support, BLOCK_STATE_AIR);
        let updates = world.step_neighbor_updates();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].position, torch);
        assert_eq!(updates[0].old_state, 4926);
        assert_eq!(updates[0].drop_item, Some(395));
        assert_eq!(world.block_state(torch), BLOCK_STATE_AIR);
    }

    #[test]
    fn crops_break_when_farmland_is_removed() {
        let mut world = WorldState::flat();
        let farmland = BlockCoord::new(-2, 79, 3);
        let crop = farmland.offset((0, 1, 0));
        world.set_block_state(farmland, 6882);
        world.set_block_state(crop, 6867);
        assert!(world.step_neighbor_updates().is_empty());

        world.set_block_state(farmland, BLOCK_STATE_AIR);
        let updates = world.step_neighbor_updates();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].position, crop);
        assert_eq!(updates[0].drop_item, Some(1065));
        assert_eq!(world.block_state(crop), BLOCK_STATE_AIR);
    }

    #[test]
    fn ground_plants_break_when_the_block_under_them_is_removed() {
        use crate::domain::block_state::{self, default_state};
        let mut world = WorldState::flat();
        let ground = BlockCoord::new(6, 70, 6);
        world.set_block_state(ground, 10);
        let above = ground.offset((0, 1, 0));
        let litter = block_state::with(default_state("leaf_litter"), "segment_amount", "3");
        assert_ne!(litter, default_state("leaf_litter"));
        let plants = [
            default_state("short_grass"),
            default_state("dead_bush"),
            default_state("short_dry_grass"),
            default_state("tall_dry_grass"),
            default_state("bush"),
            litter,
        ];
        for plant in plants {
            world.set_block_state(above, plant);
            assert!(
                world.step_neighbor_updates().is_empty(),
                "con tierra debajo no cae {plant}"
            );
            world.set_block_state(ground, BLOCK_STATE_AIR);
            assert_eq!(world.step_neighbor_updates().len(), 1, "{plant}");
            assert_eq!(world.block_state(above), BLOCK_STATE_AIR, "{plant}");
            world.set_block_state(ground, 10);
        }
    }

    #[test]
    fn breaking_a_door_support_removes_both_halves_and_drops_one_door() {
        let mut world = WorldState::flat();
        let lower = BlockCoord::new(2, 64, 2);
        let (lower_state, upper_state) =
            super::super::neighbor_updates::door_placement(889, 0.0).expect("puerta de roble");
        world.set_block_state(lower, lower_state);
        world.set_block_state(lower.offset((0, 1, 0)), upper_state);
        assert!(world.step_neighbor_updates().is_empty());

        world.set_block_state(lower.offset((0, -1, 0)), BLOCK_STATE_AIR);
        let updates = world.step_neighbor_updates();
        assert_eq!(updates.len(), 2);
        assert_eq!(world.block_state(lower), BLOCK_STATE_AIR);
        assert_eq!(world.block_state(lower.offset((0, 1, 0))), BLOCK_STATE_AIR);
        assert_eq!(
            updates
                .iter()
                .filter(|update| update.drop_item == Some(889))
                .count(),
            1
        );
        assert_eq!(
            updates
                .iter()
                .filter(|update| update.drop_item.is_none())
                .count(),
            1
        );
    }

    #[test]
    fn feet_on_the_floor_are_clear_and_a_body_inside_stone_is_not() {
        let world = WorldState::flat();
        assert!(!world.blocks_body(0.5, 64.0, 0.5));
        assert!(world.supports_body(0.5, 64.0, 0.5));
        assert!(!world.supports_body(0.5, 64.2, 0.5));
        assert!(!world.supports_body(0.5, 70.0, 0.5));
        assert!(world.blocks_body(0.5, 63.5, 0.5));
        assert!(world.passage_clear((0.5, 64.0, 0.5), (0.5, 70.0, 0.5)));
        assert!(!world.passage_clear((0.5, 64.0, 0.5), (0.5, 50.0, 0.5)));
        assert!(world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 64, 0)));
        assert!(world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 65, 0)));
        assert!(!world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(1, 64, 0)));
        assert!(!world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 66, 0)));
    }

    #[test]
    fn player_collision_uses_the_shape_of_each_block_state() {
        use crate::domain::block_state::{default_state, with};
        let mut world = WorldState::flat();
        let cell = BlockCoord::new(0, 64, 0);
        for block in ["leaf_litter", "short_grass", "lever", "redstone_wire"] {
            world.set_block_state(cell, default_state(block));
            assert!(!world.blocks_body(0.5, 64.0, 0.5), "{block}");
        }
        let slab = with(default_state("stone_slab"), "type", "bottom");
        assert!(world.set_block_state(cell, slab));
        assert!(world.blocks_body(0.5, 64.25, 0.5));
        assert!(!world.blocks_body(0.5, 64.5, 0.5));
        assert!(world.supports_body(0.5, 64.5, 0.5));
        assert!(world.passage_clear((-0.5, 64.0, 0.5), (0.5, 64.5, 0.5)));
        assert!(world.passage_clear((0.5, 64.5, 0.5), (-0.5, 64.0, 0.5)));

        // Hojas (`LeavesBlock`): cubo sólido completo, el jugador puede caminar encima.
        let leaves = default_state("oak_leaves");
        assert!(world.set_block_state(cell, leaves));
        assert!(world.blocks_body(0.5, 64.0, 0.5));
        assert!(world.supports_body(0.5, 65.0, 0.5));

        // Colocación (`BlockItem.canPlace`): bloques sin colisión sí se pueden colocar
        // donde está el jugador; los sólidos no.
        let torch = default_state("torch");
        let wire = default_state("redstone_wire");
        assert!(!world.placement_state_hits_body(0.5, 64.0, 0.5, cell, torch));
        assert!(!world.placement_state_hits_body(0.5, 64.0, 0.5, cell, wire));
        assert!(world.placement_state_hits_body(0.5, 64.0, 0.5, cell, BLOCK_STATE_STONE));
    }

    #[test]
    fn a_wall_blocks_the_segment_even_if_both_ends_are_clear() {
        let mut world = WorldState::flat();
        assert!(world.set_block_state(BlockCoord::new(1, 64, 0), BLOCK_STATE_AIR + 1));
        assert!(world.set_block_state(BlockCoord::new(1, 65, 0), BLOCK_STATE_AIR + 1));
        assert!(!world.blocks_body(0.5, 64.0, 0.5));
        assert!(!world.blocks_body(2.5, 64.0, 0.5));
        assert!(!world.passage_clear((0.5, 64.0, 0.5), (2.5, 64.0, 0.5)));
    }

    #[test]
    fn the_clock_steps_once_and_caps_a_long_pause() {
        let mut world = WorldState::flat();
        let start = Instant::now();
        assert!(world.step_drops(start).relative.is_empty());
        revealed(&mut world, 7, 0.5, 200.0, 0.5, ItemStack::one(2));
        let jumped = world.step_drops(start + Duration::from_secs(10));
        assert!(jumped.relative.len() + jumped.absolute.len() <= 20);
        let y = world.drops()[0].y;
        assert!(y > 170.0, "y={y}");
        let again = world.step_drops(start + Duration::from_secs(10));
        assert!(again.relative.is_empty() && again.absolute.is_empty());
        assert!(!world.take_dirty());
    }

    #[test]
    fn a_drop_falls_onto_the_floor_then_rests() {
        let mut world = WorldState::flat();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 8, 0.5, 70.0, 0.5, ItemStack::one(2));
        let mut rested = false;
        for _ in 0..40 {
            now += Duration::from_millis(1_000);
            let events = world.step_drops(now);
            let y = world.drops()[0].y;
            if (y - 64.0).abs() < 0.02 && events.relative.is_empty() && events.absolute.is_empty() {
                rested = true;
                break;
            }
        }
        assert!(rested, "y={}", world.drops()[0].y);
        now += Duration::from_millis(1_000);
        let events = world.step_drops(now);
        assert!(events.relative.is_empty() && events.absolute.is_empty());
        assert!((world.drops()[0].y - 64.0).abs() < 0.02);
        assert!(!world.take_dirty());
    }

    #[test]
    fn pickup_waits_ten_ticks_and_matching_stacks_merge() {
        let mut world = WorldState::flat();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 4, 0.5, 64.0, 0.5, ItemStack::one(2));
        revealed(&mut world, 5, 0.5, 64.0, 0.5, ItemStack::one(2));
        revealed(&mut world, 6, 0.5, 64.0, 0.5, ItemStack::one(3));
        assert!(world.drops_near(0.5, 64.0, 0.5).is_empty());
        now += Duration::from_millis(50);
        let events = world.step_drops(now);
        assert_eq!(world.drops().len(), 2);
        assert!(events.removed.contains(&5));
        assert_eq!(
            world
                .drops()
                .iter()
                .find(|drop| drop.entity_id == 4)
                .unwrap()
                .stack
                .count,
            2
        );
        for _ in 0..8 {
            now += Duration::from_millis(50);
            world.step_drops(now);
        }
        assert!(world.drops_near(0.5, 64.0, 0.5).is_empty());
        now += Duration::from_millis(50);
        world.step_drops(now);
        let near = world.drops_near(0.5, 64.0, 0.5);
        assert_eq!(near.len(), 2);
    }

    #[test]
    fn a_full_stack_does_not_absorb_another() {
        let mut world = WorldState::flat();
        let mut now = Instant::now();
        world.step_drops(now);
        let mut full = ItemStack::one(2);
        full.count = 64;
        revealed(&mut world, 1, 2.5, 80.0, 2.5, full);
        revealed(&mut world, 2, 2.5, 80.0, 2.5, ItemStack::one(2));
        now += Duration::from_millis(50);
        world.step_drops(now);
        assert_eq!(world.drops().len(), 2);
    }

    #[test]
    fn priming_puts_the_body_at_the_centre_of_the_block() {
        let mut world = WorldState::flat();
        world.prime(3, BlockCoord::new(2, 64, -1), 80);
        assert_eq!(world.primed().len(), 1);
        let primed = world.primed()[0];
        assert_eq!(primed.entity_id, 3);
        assert_eq!(primed.fuse, 80);
        assert_eq!(
            primed.body,
            PrimedBody {
                x: 2.5,
                y: 64.0,
                z: -0.5,
                vx: 0.0,
                vy: 0.0,
                vz: 0.0,
                on_ground: false,
            }
        );
    }

    #[test]
    fn the_fuse_is_counted_down_by_the_caller() {
        let mut world = WorldState::flat();
        world.prime(1, BlockCoord::new(0, 64, 0), 2);
        world.prime(2, BlockCoord::new(5, 64, 5), 1);
        for primed in world.primed_mut().iter_mut() {
            primed.fuse -= 1;
        }
        assert_eq!(world.primed()[0].fuse, 1);
        assert_eq!(world.primed()[1].fuse, 0);
    }

    #[test]
    fn drops_despawn_after_five_minutes() {
        let mut world = WorldState::flat();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 9, 0.5, 64.0, 0.5, ItemStack::one(2));
        for _ in 0..300 {
            now += Duration::from_millis(1_000);
            world.step_drops(now);
        }
        assert!(world.drops().is_empty());
    }

    fn sand() -> i32 {
        crate::domain::falling_states::FALLING_STATES[0]
    }

    #[test]
    fn a_falling_block_with_air_below_starts_and_one_on_stone_does_not() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 70, 0), sand());
        let started = world.check_falling(7, BlockCoord::new(0, 70, 0));
        assert_eq!(started, Some((7, sand(), 0.5, 70.0, 0.5)));
        assert_eq!(
            world.block_state(BlockCoord::new(0, 70, 0)),
            BLOCK_STATE_AIR
        );
        assert_eq!(world.falling().len(), 1);
        // Apoyada en la piedra del suelo no cae.
        world.set_block_state(BlockCoord::new(1, 64, 0), sand());
        assert_eq!(world.check_falling(8, BlockCoord::new(1, 64, 0)), None);
        assert_eq!(world.block_state(BlockCoord::new(1, 64, 0)), sand());
        assert_eq!(world.falling().len(), 1);
    }

    #[test]
    fn a_falling_block_falls_and_lands_placing_itself() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(2, 70, 2), sand());
        world
            .check_falling(9, BlockCoord::new(2, 70, 2))
            .expect("empieza a caer");
        let mut landed = None;
        for _ in 0..40 {
            let events = world.step_falling(1);
            if let Some(placed) = events.placed.first() {
                landed = Some((*placed, events.removed.clone()));
                break;
            }
        }
        let ((cell, state), removed) = landed.expect("aterriza");
        assert_eq!(cell, BlockCoord::new(2, 64, 2));
        assert_eq!(state, sand());
        assert_eq!(world.block_state(cell), sand());
        assert!(removed.contains(&9));
        assert!(world.falling().is_empty());
    }
