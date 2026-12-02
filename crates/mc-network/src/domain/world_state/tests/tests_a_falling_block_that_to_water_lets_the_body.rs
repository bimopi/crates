
    #[test]
    fn a_falling_block_that_lands_on_a_filled_cell_drops_an_item() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(4, 70, 4), sand());
        world
            .check_falling(12, BlockCoord::new(4, 70, 4))
            .expect("empieza a caer");
        // Se rellena la casilla de destino y la de debajo: no cabe, así que suelta
        // el objeto de arena en vez de colocarse.
        world.set_block_state(BlockCoord::new(4, 70, 4), BLOCK_STATE_AIR + 1);
        world.set_block_state(BlockCoord::new(4, 69, 4), BLOCK_STATE_AIR + 1);
        let events = world.step_falling(1);
        assert!(events.removed.contains(&12));
        assert!(events.placed.is_empty());
        // El tick tiene que anunciarlo: antes el objeto se quedaba oculto para siempre.
        assert_eq!(events.dropped.len(), 1);
        assert_eq!(events.dropped[0].entity_id, 12);
        assert_eq!(
            world.block_state(BlockCoord::new(4, 70, 4)),
            BLOCK_STATE_AIR + 1
        );
        assert!(world.falling().is_empty());
        world.reveal_drop(12);
        let drops = world.drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].stack, ItemStack::one(88));
    }

    #[test]
    fn an_overflowing_fluid_queue_keeps_no_duplicates() {
        let mut world = WorldState::flat();
        let cells: Vec<BlockCoord> = (0..80)
            .flat_map(|x| (0..80).map(move |z| BlockCoord::new(x, 100, z)))
            .collect();
        for cell in &cells {
            world.set_block_state(*cell, fluid::WATER);
        }
        assert!(world.fluids.len() > MAX_FLUID_UPDATES);
        world.step_fluids();
        // Las que quedaron para el siguiente tic se vuelven a despertar: no se duplican.
        for cell in &cells {
            world.wake_fluid(*cell);
        }
        let unique: HashSet<BlockCoord> = world.fluids.iter().copied().collect();
        assert_eq!(unique.len(), world.fluids.len());
        assert_eq!(world.fluid_pending.len(), world.fluids.len());
    }

    #[test]
    fn a_block_falling_into_the_void_is_removed() {
        let mut world = WorldState::flat();
        // Una columna vacía hasta el fondo del mundo.
        for y in MIN_Y..=70 {
            world.set_block_state(BlockCoord::new(6, y, 6), BLOCK_STATE_AIR);
        }
        world.set_block_state(BlockCoord::new(6, 70, 6), sand());
        world
            .check_falling(13, BlockCoord::new(6, 70, 6))
            .expect("empieza a caer");
        let mut removed = false;
        for _ in 0..2000 {
            if world.step_falling(1).removed.contains(&13) {
                removed = true;
                break;
            }
        }
        assert!(removed, "cae al vacío y se retira");
        assert!(world.falling().is_empty());
    }

    #[test]
    fn a_water_source_spreads_to_the_sides_and_falls() {
        let mut world = WorldState::flat();
        // Sobre suelo: se derrama a los cuatro lados.
        let source = BlockCoord::new(0, 80, 0);
        world.set_block_state(
            BlockCoord::new(0, 79, 0),
            crate::domain::flat_world::BLOCK_STATE_STONE,
        );
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        let changes = world.step_fluids();
        assert_eq!(changes.len(), 4);
        assert_eq!(world.block_state(source), fluid::WATER);
        for side in [
            source.offset((0, 0, -1)),
            source.offset((0, 0, 1)),
            source.offset((-1, 0, 0)),
            source.offset((1, 0, 0)),
        ] {
            assert_eq!(world.block_state(side), fluid::WATER + 1, "{side:?}");
        }

        // En el aire solo cae, en columna, y no se derrama.
        let high = BlockCoord::new(10, 70, 10);
        world.set_block_state(high, fluid::WATER);
        world.wake_fluid(high);
        world.step_fluids();
        assert_eq!(world.block_state(high.offset((0, -1, 0))), fluid::WATER + 8);
        assert_eq!(world.block_state(high.offset((1, 0, 0))), BLOCK_STATE_AIR);
    }

    #[test]
    fn chunk_block_states_overlay_negative_chunk_coordinates() {
        let mut world = WorldState::flat();
        let top = BlockCoord::new(-17, 63, -1);
        let bottom = BlockCoord::new(-32, -64, -16);
        world.set_block_state(top, fluid::WATER);
        world.set_block_state(bottom, fluid::LAVA);

        let states = world.chunk_block_states(-2, -1);
        let top_index = 7 * 4096 + 15 * 256 + 15 * 16 + 15;

        assert_eq!(states.len(), SECTION_COUNT * 4096);
        assert_eq!(states[0], fluid::LAVA);
        assert_eq!(states[top_index], fluid::WATER);
        assert_eq!(
            states[top_index - 1],
            crate::domain::flat_world::BLOCK_STATE_STONE
        );
        assert!(world.chunk_is_edited(-2, -1));
        assert!(!world.chunk_is_edited(-1, -1));
    }

    #[test]
    fn removing_the_source_lets_the_water_dry_up() {
        let mut world = WorldState::flat();
        let source = BlockCoord::new(4, 80, 4);
        world.set_block_state(
            BlockCoord::new(4, 79, 4),
            crate::domain::flat_world::BLOCK_STATE_STONE,
        );
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        world.step_fluids();
        assert_eq!(
            world.block_state(source.offset((0, 0, 1))),
            fluid::WATER + 1
        );
        // Sin fuente, el agua que fluía se seca.
        world.set_block_state(source, BLOCK_STATE_AIR);
        world.wake_fluid(source);
        for _ in 0..8 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(source), BLOCK_STATE_AIR);
        assert_eq!(world.block_state(source.offset((0, 0, 1))), BLOCK_STATE_AIR);
    }

    #[test]
    fn a_source_dropped_onto_the_ground_makes_one_puddle() {
        // Como vanilla: una fuente que cae sobre el suelo forma un charco de unos 113
        // bloques (rombo de radio 7), más la columna de caída. No se apila.
        let mut world = WorldState::flat();
        let source = BlockCoord::new(0, 90, 0);
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        for _ in 0..200 {
            world.step_fluids();
        }
        let mut count = 0usize;
        for x in -40..=40 {
            for y in 40..=95 {
                for z in -40..=40 {
                    if fluid::is_fluid(world.block_state(BlockCoord::new(x, y, z))) {
                        count += 1;
                    }
                }
            }
        }
        assert!((100..=160).contains(&count), "charco de {count} bloques");
    }

    #[test]
    fn water_going_down_a_slope_does_not_flood_the_bottom() {
        let mut world = WorldState::flat();
        // Dieciséis peldaños hacia +x. La fuente está en el más alto.
        for step in 0..16 {
            let y = 90 - step;
            for z in -8..=8 {
                world.set_block_state(BlockCoord::new(step, y, z), BLOCK_STATE_STONE);
            }
        }
        let source = BlockCoord::new(0, 91, 0);
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        for _ in 0..400 {
            world.step_fluids();
        }
        // El primer descenso sigue mojado, pero no reinicia un charco de radio 7
        // ni llega al último peldaño.
        assert!(fluid::is_water(
            world.block_state(BlockCoord::new(1, 90, 0))
        ));
        assert_eq!(
            world.block_state(BlockCoord::new(1, 90, 8)),
            BLOCK_STATE_AIR
        );
        assert_eq!(
            world.block_state(BlockCoord::new(15, 76, 0)),
            BLOCK_STATE_AIR
        );
    }

    #[test]
    fn water_on_a_floor_never_flows_past_seven_blocks() {
        // Regresión: el agua no puede extenderse sin límite (antes llenaba el mundo).
        let mut world = WorldState::flat();
        for x in -20..=20 {
            for z in -20..=20 {
                world.set_block_state(
                    BlockCoord::new(x, 79, z),
                    crate::domain::flat_world::BLOCK_STATE_STONE,
                );
            }
        }
        let source = BlockCoord::new(0, 80, 0);
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        for _ in 0..300 {
            world.step_fluids();
        }
        for x in -20..=20 {
            for z in -20..=20 {
                for y in 80..=84 {
                    let cell = BlockCoord::new(x, y, z);
                    if fluid::is_fluid(world.block_state(cell)) {
                        assert!(x.abs().max(z.abs()) <= 7, "agua fuera de rango en {cell:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_lava_source_flows_the_same_way() {
        let mut world = WorldState::flat();
        let source = BlockCoord::new(-3, 80, -3);
        world.set_block_state(
            BlockCoord::new(-3, 79, -3),
            crate::domain::flat_world::BLOCK_STATE_STONE,
        );
        world.set_block_state(source, fluid::LAVA);
        world.wake_fluid(source);
        world.step_fluids();
        // La lava baja dos niveles por bloque, como `LavaFluid` en vanilla.
        assert_eq!(world.block_state(source.offset((0, 0, 1))), fluid::LAVA + 2);
        world.set_block_state(source, BLOCK_STATE_AIR);
        world.wake_fluid(source);
        for _ in 0..8 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(source.offset((0, 0, 1))), BLOCK_STATE_AIR);
    }

    #[test]
    fn water_meeting_lava_makes_obsidian_cobble_or_stone() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(1, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::LAVA);
        world.set_block_state(BlockCoord::new(1, 80, 0), fluid::WATER);
        world.step_fluids();
        assert_eq!(
            world.block_state(BlockCoord::new(0, 80, 0)),
            fluid::OBSIDIAN
        );

        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 79, 1), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(1, 79, 1), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::LAVA);
        world.step_fluids();
        let flowing = BlockCoord::new(0, 80, 1);
        assert_eq!(world.block_state(flowing), fluid::LAVA + 2);
        world.set_block_state(BlockCoord::new(1, 80, 1), fluid::WATER);
        world.step_fluids();
        assert_eq!(world.block_state(flowing), fluid::COBBLESTONE);

        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::WATER);
        world.set_block_state(BlockCoord::new(0, 81, 0), fluid::LAVA);
        world.step_fluids();
        assert_eq!(
            world.block_state(BlockCoord::new(0, 80, 0)),
            BLOCK_STATE_STONE
        );
        assert_eq!(world.block_state(BlockCoord::new(0, 81, 0)), fluid::LAVA);
    }

    #[test]
    fn lava_onto_flowing_water_keeps_the_stone() {
        // La lava se decide antes y anota piedra. El agua que fluye, sin alimento,
        // anota aire en la misma celda. Si gana la última escritura, la piedra
        // desaparece en el mismo tic en que se formó.
        let mut world = WorldState::flat();
        let water = BlockCoord::new(0, 80, 0);
        let lava = BlockCoord::new(0, 81, 0);
        world.set_block_state(lava, fluid::LAVA);
        world.set_block_state(water, fluid::WATER + 3);
        world.step_fluids();
        assert_eq!(world.block_state(water), BLOCK_STATE_STONE);
        assert_eq!(world.block_state(lava), fluid::LAVA);
        let beside = BlockCoord::new(1, 80, 0);
        world.set_block_state(beside, DIRT);
        for _ in 0..40 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(water), BLOCK_STATE_STONE);
        assert_eq!(world.block_state(beside), DIRT);
    }

    /// Tierra colocada junto a obsidiana, adoquín o piedra. El fluido que sigue
    /// activo al lado no se come ni el producto ni el bloque nuevo.
    #[test]
    fn a_block_placed_beside_a_fluid_product_stays() {
        let mut world = WorldState::flat();
        let lava = BlockCoord::new(0, 80, 0);
        let water = BlockCoord::new(1, 80, 0);
        world.set_block_state(lava.offset((0, -1, 0)), BLOCK_STATE_STONE);
        world.set_block_state(water.offset((0, -1, 0)), BLOCK_STATE_STONE);
        world.set_block_state(lava, fluid::LAVA);
        world.set_block_state(water, fluid::WATER);
        world.step_fluids();
        assert_eq!(world.block_state(lava), fluid::OBSIDIAN);
        let beside = BlockCoord::new(0, 80, -1);
        world.set_block_state(beside, DIRT);
        world.set_block_state(water, DIRT);
        for _ in 0..40 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(lava), fluid::OBSIDIAN);
        assert_eq!(world.block_state(beside), DIRT);
        assert_eq!(world.block_state(water), DIRT);

        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 79, 1), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(1, 79, 1), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::LAVA);
        world.step_fluids();
        let flowing = BlockCoord::new(0, 80, 1);
        assert_eq!(world.block_state(flowing), fluid::LAVA + 2);
        world.set_block_state(BlockCoord::new(1, 80, 1), fluid::WATER);
        world.step_fluids();
        assert_eq!(world.block_state(flowing), fluid::COBBLESTONE);
        let beside = BlockCoord::new(-1, 80, 1);
        world.set_block_state(beside, DIRT);
        for _ in 0..40 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(flowing), fluid::COBBLESTONE);
        assert_eq!(world.block_state(beside), DIRT);

        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        let stone = BlockCoord::new(0, 80, 0);
        world.set_block_state(stone, fluid::WATER);
        world.set_block_state(BlockCoord::new(0, 81, 0), fluid::LAVA);
        world.step_fluids();
        assert_eq!(world.block_state(stone), BLOCK_STATE_STONE);
        let beside = BlockCoord::new(1, 80, 0);
        world.set_block_state(beside, DIRT);
        for _ in 0..40 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(stone), BLOCK_STATE_STONE);
        assert_eq!(world.block_state(beside), DIRT);
        assert_eq!(world.block_state(BlockCoord::new(0, 81, 0)), fluid::LAVA);
    }

    #[test]
    fn water_lets_the_body_through_and_covers_the_eyes_one_block_up() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::WATER);
        assert!(!world.blocks_body(0.5, 80.0, 0.5));
        assert!(world.body_in_water(0.5, 80.0, 0.5));
        assert!(!world.eyes_in_water(0.5, 80.0, 0.5));
        world.set_block_state(BlockCoord::new(0, 81, 0), fluid::WATER);
        assert!(world.eyes_in_water(0.5, 80.0, 0.5));
        world.set_block_state(BlockCoord::new(0, 81, 0), BLOCK_STATE_AIR);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::LAVA);
        assert!(world.body_in_lava(0.5, 80.0, 0.5));
        assert!(!world.body_in_water(0.5, 80.0, 0.5));
    }
