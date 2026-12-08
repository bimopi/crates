
#[cfg(test)]
mod tests {
    use super::super::block_update;
    use super::super::level::test_level::TestLevel;
    use super::*;

    fn at(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new(x, y, z)
    }

    /// Repite ticks aleatorios sobre una casilla, como si el azar la eligiera siempre.
    fn tick_times(level: &mut TestLevel, position: BlockCoord, times: usize) {
        for _ in 0..times {
            let state = level.state(position);
            if is_randomly_ticking(state) {
                random_tick(level, position, state);
            }
            block_update::run_tick(level);
        }
    }

    #[test]
    fn only_growing_blocks_tick() {
        assert!(is_randomly_ticking(block_state::default_state(
            "grass_block"
        )));
        assert!(is_randomly_ticking(block_state::default_state("wheat")));
        let ripe = block_state::with_int(block_state::default_state("wheat"), "age", 7);
        assert!(!is_randomly_ticking(ripe));
        assert!(!is_randomly_ticking(block_state::default_state("stone")));
        assert!(!is_randomly_ticking(BLOCK_STATE_AIR));
        let leaves = block_state::default_state("oak_leaves");
        assert!(
            is_randomly_ticking(leaves),
            "por defecto distancia 7 y no persistentes"
        );
        assert!(!is_randomly_ticking(block_state::with_bool(
            leaves,
            "persistent",
            true
        )));
        assert!(is_randomly_ticking(fluid::LAVA));
    }

    #[test]
    fn grass_spreads_to_lit_dirt_and_dies_under_a_block() {
        let mut level = TestLevel::default();
        let grass = at(0, 5, 0);
        level.named(grass, "grass_block");
        for (x, z) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            level.named(at(x, 5, z), "dirt");
        }
        tick_times(&mut level, grass, 200);
        let converted = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .filter(|&(x, z)| block_state::is(level.state(at(x, 5, z)), "grass_block"))
            .count();
        assert!(converted >= 3, "se extendió a {converted}");
        // Sin luz no se extiende.
        let mut dark = TestLevel {
            sky: 0,
            ..TestLevel::default()
        };
        dark.named(grass, "grass_block");
        dark.named(at(1, 5, 0), "dirt");
        tick_times(&mut dark, grass, 200);
        assert!(block_state::is(dark.state(at(1, 5, 0)), "dirt"));
        // Con un bloque opaco encima, muere.
        level.named(at(0, 6, 0), "stone");
        tick_times(&mut level, grass, 1);
        assert!(block_state::is(level.state(grass), "dirt"));
    }

    #[test]
    fn crops_grow_with_light_and_faster_on_wet_farmland() {
        let mut level = TestLevel::default();
        let wet = block_state::with_int(block_state::default_state("farmland"), "moisture", 7);
        let dry = block_state::default_state("farmland");
        level.put(at(0, 4, 0), wet);
        level.put(at(10, 4, 0), dry);
        assert!(
            growth_speed(&level, at(0, 5, 0), "wheat")
                > growth_speed(&level, at(10, 5, 0), "wheat")
        );
        let wheat = at(0, 5, 0);
        level.named(wheat, "wheat");
        tick_times(&mut level, wheat, 400);
        assert_eq!(block_state::get_int(level.state(wheat), "age"), Some(7));
        let mut dark = TestLevel {
            sky: 5,
            ..TestLevel::default()
        };
        dark.put(at(0, 4, 0), wet);
        dark.named(wheat, "wheat");
        tick_times(&mut dark, wheat, 400);
        assert_eq!(block_state::get_int(dark.state(wheat), "age"), Some(0));
    }

    #[test]
    fn a_ripe_stem_places_its_fruit_and_reverts_when_it_is_taken() {
        let mut level = TestLevel {
            floor: 5,
            ..TestLevel::default()
        };
        let stem = at(0, 5, 0);
        level.put(at(0, 4, 0), block_state::default_state("farmland"));
        level.put(
            stem,
            block_state::with_int(block_state::default_state("pumpkin_stem"), "age", 7),
        );
        for x in -1..=1 {
            for z in -1..=1 {
                if (x, z) != (0, 0) {
                    level.named(at(x, 4, z), "dirt");
                }
            }
        }
        tick_times(&mut level, stem, 600);
        let state = level.state(stem);
        assert!(
            block_state::is(state, "attached_pumpkin_stem"),
            "{}",
            block_state::name(state)
        );
        let facing = facing_of(state).unwrap();
        assert!(block_state::is(level.state(facing.step(stem)), "pumpkin"));
        level.set(facing.step(stem), BLOCK_STATE_AIR);
        block_update::run_tick(&mut level);
        assert!(block_state::is(level.state(stem), "pumpkin_stem"));
    }

    #[test]
    fn sugar_cane_and_cactus_grow_three_high() {
        let mut level = TestLevel::default();
        let cane = at(0, 5, 0);
        level.named(at(0, 4, 0), "sand");
        level.put(at(1, 4, 0), fluid::WATER);
        level.named(cane, "sugar_cane");
        for _ in 0..200 {
            for y in 5..=7 {
                let cell = at(0, y, 0);
                tick_times(&mut level, cell, 1);
            }
        }
        assert!(block_state::is(level.state(at(0, 7, 0)), "sugar_cane"));
        assert_eq!(level.state(at(0, 8, 0)), BLOCK_STATE_AIR);

        let mut level = TestLevel::default();
        let cactus = at(0, 5, 0);
        level.named(at(0, 4, 0), "sand");
        level.named(cactus, "cactus");
        for _ in 0..300 {
            for y in 5..=7 {
                tick_times(&mut level, at(0, y, 0), 1);
            }
        }
        // Crece o le sale una flor (a la edad 8, que corta el crecimiento como en vanilla).
        let second = level.state(at(0, 6, 0));
        assert!(block_state::is(second, "cactus") || block_state::is(second, "cactus_flower"));
        assert!(
            !block_state::is(level.state(at(0, 8, 0)), "cactus"),
            "tres de alto como mucho"
        );
        // La caña sin agua al lado se rompe.
        let mut dry = TestLevel::default();
        dry.named(at(0, 4, 0), "sand");
        dry.named(at(0, 5, 0), "sugar_cane");
        dry.sim.note_change(at(0, 4, 0));
        block_update::run_tick(&mut dry);
        block_update::run_tick(&mut dry);
        assert_eq!(dry.state(at(0, 5, 0)), BLOCK_STATE_AIR);
    }

    #[test]
    fn bamboo_grows_up_from_a_sapling() {
        let mut level = TestLevel::default();
        level.named(at(0, 4, 0), "dirt");
        level.named(at(0, 5, 0), "bamboo_sapling");
        tick_times(&mut level, at(0, 5, 0), 100);
        assert!(block_state::is(level.state(at(0, 6, 0)), "bamboo"));
        for _ in 0..200 {
            for y in 6..=12 {
                tick_times(&mut level, at(0, y, 0), 1);
            }
        }
        assert!(block_state::is(level.state(at(0, 8, 0)), "bamboo"));
    }

    #[test]
    fn leaves_far_from_logs_decay_and_near_ones_stay() {
        let mut level = TestLevel::default();
        let log = at(0, 5, 0);
        level.named(log, "oak_log");
        let near = at(1, 5, 0);
        let far = at(2, 5, 0);
        level.set(near, block_state::default_state("oak_leaves"));
        level.set(far, block_state::default_state("oak_leaves"));
        for _ in 0..3 {
            block_update::run_tick(&mut level);
        }
        assert_eq!(block_state::get_int(level.state(near), "distance"), Some(1));
        assert_eq!(block_state::get_int(level.state(far), "distance"), Some(2));
        assert!(!is_randomly_ticking(level.state(near)));
        // Sin el tronco, la distancia sube a 7 y se pudren soltando su botín.
        level.set(log, BLOCK_STATE_AIR);
        for _ in 0..10 {
            block_update::run_tick(&mut level);
        }
        assert_eq!(block_state::get_int(level.state(near), "distance"), Some(7));
        tick_times(&mut level, near, 1);
        tick_times(&mut level, far, 1);
        assert_eq!(level.state(near), BLOCK_STATE_AIR);
        assert_eq!(level.state(far), BLOCK_STATE_AIR);
        assert_eq!(level.sim.broken.len(), 2);
        // Las del jugador (persistentes) no se pudren.
        let mut placed = TestLevel::default();
        let leaves =
            block_state::with_bool(block_state::default_state("oak_leaves"), "persistent", true);
        placed.set(near, leaves);
        tick_times(&mut placed, near, 5);
        assert_eq!(placed.state(near), leaves);
    }

    #[test]
    fn ice_and_snow_melt_next_to_bright_light() {
        let mut level = TestLevel::default();
        level.named(at(0, 5, 0), "ice");
        level.named(at(2, 5, 0), "snow");
        level.block_light = 10;
        tick_times(&mut level, at(0, 5, 0), 1);
        tick_times(&mut level, at(2, 5, 0), 1);
        assert!(block_state::is(level.state(at(0, 5, 0)), "ice"));
        assert!(block_state::is(level.state(at(2, 5, 0)), "snow"));
        level.block_light = 14;
        tick_times(&mut level, at(0, 5, 0), 1);
        tick_times(&mut level, at(2, 5, 0), 1);
        assert_eq!(level.state(at(0, 5, 0)), fluid::WATER);
        assert_eq!(level.state(at(2, 5, 0)), BLOCK_STATE_AIR);
    }

    #[test]
    fn farmland_dries_without_water_and_wets_with_it() {
        let mut level = TestLevel::default();
        let farmland = at(0, 5, 0);
        level.put(
            farmland,
            block_state::with_int(block_state::default_state("farmland"), "moisture", 2),
        );
        tick_times(&mut level, farmland, 2);
        assert_eq!(
            block_state::get_int(level.state(farmland), "moisture"),
            Some(0)
        );
        tick_times(&mut level, farmland, 1);
        assert!(block_state::is(level.state(farmland), "dirt"));
        let mut wet = TestLevel::default();
        wet.named(farmland, "farmland");
        wet.put(at(3, 5, 0), fluid::WATER);
        tick_times(&mut wet, farmland, 1);
        assert_eq!(
            block_state::get_int(wet.state(farmland), "moisture"),
            Some(7)
        );
        // Con un cultivo encima no vuelve a tierra aunque se seque.
        let mut crop = TestLevel::default();
        crop.named(farmland, "farmland");
        crop.named(at(0, 6, 0), "wheat");
        tick_times(&mut crop, farmland, 3);
        assert!(block_state::is(crop.state(farmland), "farmland"));
    }

    #[test]
    fn saplings_grow_into_a_tree() {
        let mut level = TestLevel {
            floor: 5,
            ..TestLevel::default()
        };
        let sapling = at(0, 5, 0);
        level.named(at(0, 4, 0), "dirt");
        level.named(sapling, "oak_sapling");
        tick_times(&mut level, sapling, 400);
        assert!(block_state::is(level.state(sapling), "oak_log"));
        assert!(block_state::is(level.state(at(0, 8, 0)), "oak_log"));
        let leaves = (-2..=2)
            .flat_map(|x| (-2..=2).flat_map(move |z| (6..=12).map(move |y| at(x, y, z))))
            .filter(|&cell| block_state::is(level.state(cell), "oak_leaves"))
            .count();
        assert!(leaves > 20, "copa de {leaves} hojas");
        // Las hojas del árbol no se pudren: todas quedan a menos de 7 del tronco.
        for _ in 0..3 {
            block_update::run_tick(&mut level);
        }
        let decaying = (-2..=2)
            .flat_map(|x| (-2..=2).flat_map(move |z| (6..=12).map(move |y| at(x, y, z))))
            .filter(|&cell| {
                let state = level.state(cell);
                block_state::is(state, "oak_leaves") && is_randomly_ticking(state)
            })
            .count();
        assert_eq!(decaying, 0);
    }

    #[test]
    fn lava_sets_nearby_wood_on_fire() {
        let mut lit = false;
        for seed in 1..40u64 {
            let mut level = TestLevel::default();
            level.sim.random = super::super::scheduled_ticks::TickRandom::new(seed);
            let lava = at(0, 5, 0);
            level.put(lava, fluid::LAVA);
            for x in -2..=2 {
                for z in -2..=2 {
                    level.named(at(x, 7, z), "oak_planks");
                    if (x, z) != (0, 0) {
                        level.named(at(x, 5, z), "oak_planks");
                    }
                }
            }
            for _ in 0..20 {
                random_tick(&mut level, lava, fluid::LAVA);
            }
            if level.writes.iter().any(|(_, state)| fire::is_fire(*state)) {
                lit = true;
                break;
            }
        }
        assert!(lit);
    }

    #[test]
    fn chorus_flower_grows_into_branching_chorus_plant() {
        let mut level = TestLevel::default();
        level.sim.random = super::super::scheduled_ticks::TickRandom::new(7);
        let root = at(0, 65, 0);
        level.named(at(0, 64, 0), "end_stone");
        level.named(root, "chorus_flower");
        assert!(is_randomly_ticking(level.state(root)));
        for _ in 0..8 {
            let positions: Vec<_> = level
                .blocks
                .keys()
                .copied()
                .filter(|pos| block_state::is(level.state(*pos), "chorus_flower"))
                .collect();
            for pos in positions {
                let st = level.state(pos);
                if is_randomly_ticking(st) {
                    random_tick(&mut level, pos, st);
                }
            }
        }
        assert!(
            block_state::is(level.state(root), "chorus_plant"),
            "la raíz crece a chorus_plant"
        );
        let flowers = level
            .blocks
            .values()
            .filter(|&&s| block_state::is(s, "chorus_flower"))
            .count();
        assert!(flowers >= 1, "mantiene flores en las puntas");
        let ripe_flower = block_state::with_int(block_state::default_state("chorus_flower"), "age", 5);
        assert!(!is_randomly_ticking(ripe_flower));
    }
}
