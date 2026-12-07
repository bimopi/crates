
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhaustion_spends_saturation_before_food() {
        let mut vitals = Vitals::FULL;
        add_exhaustion(&mut vitals, 4.1, 2);
        assert_eq!(vitals.food, 20);
        assert_eq!(vitals.saturation, 4.0);
        assert!((vitals.exhaustion - 0.1).abs() < 0.001);

        vitals.saturation = 0.0;
        vitals.exhaustion = 0.0;
        add_exhaustion(&mut vitals, 4.01, 2);
        assert_eq!(vitals.food, 19);

        vitals.food = 10;
        vitals.exhaustion = 0.0;
        add_exhaustion(&mut vitals, 4.01, 0);
        assert_eq!(vitals.food, 10);
    }

    #[test]
    fn starvation_follows_the_difficulty() {
        let mut normal = Vitals::FULL;
        normal.food = 0;
        normal.saturation = 0.0;
        tick_vitals(&mut normal, 80, 2);
        assert_eq!(normal.health, 19.0);

        let mut almost_dead = normal;
        almost_dead.health = 1.0;
        tick_vitals(&mut almost_dead, 80, 2);
        assert_eq!(almost_dead.health, 1.0);

        tick_vitals(&mut almost_dead, 80, 3);
        assert_eq!(almost_dead.health, 0.0);
    }

    #[test]
    fn bedrock_does_not_break_and_stone_needs_a_pickaxe() {
        assert_eq!(break_time(88, None), None);
        assert_eq!(break_time(0, None), None);
        assert_eq!(break_time(10, None), Some(Duration::from_millis(750)));
        assert_eq!(dropped_item(1, None), None);
        assert_eq!(dropped_item(1, Some(1027)), Some(1));
        assert_eq!(dropped_item(88, None), None);
    }

    #[test]
    fn tool_speed_and_tier_change_the_break_time() {
        // Piedra: dureza 1.5 y pico obligatorio de nivel 1.
        assert_eq!(break_time(1, None), Some(Duration::from_millis(7_500)));
        assert_eq!(
            break_time(1, Some(1027)),
            Some(Duration::from_millis(1_150))
        );
        assert_eq!(break_time(1, Some(1052)), Some(Duration::from_millis(300)));
        // Tierra: dureza 0.5 y no exige herramienta.
        assert_eq!(break_time(10, None), Some(Duration::from_millis(750)));
    }

    #[test]
    fn obsidian_needs_a_high_tier_pickaxe() {
        // Obsidiana: dureza 50 y pico de nivel 4.
        assert_eq!(
            break_time(4925, Some(1052)),
            Some(Duration::from_millis(9_400))
        );
        assert_eq!(
            break_time(4925, Some(1047)),
            Some(Duration::from_millis(41_700))
        );
    }

    #[test]
    fn drops_depend_on_the_tool() {
        assert_eq!(dropped_item(1, None), None);
        assert_eq!(dropped_item(1, Some(1027)), Some(1));
        assert_eq!(dropped_item(10, None), Some(55));
        assert_eq!(dropped_item(4925, Some(1052)), Some(394));
        assert_eq!(dropped_item(4925, Some(1047)), None);
    }

    #[test]
    fn can_harvest_checks_the_tool_kind_and_tier() {
        assert!(can_harvest(10, None));
        assert!(!can_harvest(1, None));
        assert!(can_harvest(1, Some(1027)));
        assert!(!can_harvest(1, Some(1028)));
    }

    #[test]
    fn falling_three_blocks_is_safe_and_the_void_starts_below_the_world() {
        // `LivingEntity.calculateFallDamage` en 26.3 usa `floor(distance + 1e-6 - 3.0)`.
        assert_eq!(fall_damage(3.0), 0.0);
        assert_eq!(fall_damage(3.5), 0.0);
        assert_eq!(fall_damage(4.0), 1.0);
        assert_eq!(fall_damage(5.5), 2.0);
        assert_eq!(step_fall(0.0, 2.0, true), (0.0, 0.0));
        assert_eq!(step_fall(0.0, 5.0, true), (0.0, 2.0));
        assert_eq!(step_fall(4.0, 1.0, false), (5.0, 0.0));
        assert_eq!(step_fall(4.5, 0.0, true), (0.0, 1.0));
        assert!(!in_void(-128.0));
        assert!(in_void(-128.1));
        assert!(!in_void(64.0));
    }

    #[test]
    fn air_lasts_fifteen_seconds_then_drowning_hits_every_second() {
        let mut breath = Breath::FRESH;
        for _ in 0..MAX_AIR {
            assert_eq!(step_breath(&mut breath, true, true, false), None);
        }
        assert_eq!(breath.air, 0);
        for _ in 0..19 {
            assert_eq!(step_breath(&mut breath, true, true, false), None);
        }
        assert_eq!(
            step_breath(&mut breath, true, true, false),
            Some((DROWN_DAMAGE, Hazard::Drown))
        );
        assert_eq!(breath.air, 0);
    }

    #[test]
    fn air_comes_back_four_points_a_tick_with_the_head_out() {
        let mut breath = Breath::FRESH;
        breath.air = 1;
        assert_eq!(step_breath(&mut breath, false, true, false), None);
        assert_eq!(breath.air, 5);
        breath.air = MAX_AIR - 1;
        step_breath(&mut breath, false, false, false);
        assert_eq!(breath.air, MAX_AIR);
    }

    #[test]
    fn lava_burns_for_fifteen_seconds_and_water_puts_it_out() {
        let mut breath = Breath::FRESH;
        assert_eq!(
            step_breath(&mut breath, false, false, true),
            Some((LAVA_DAMAGE + FIRE_DAMAGE, Hazard::Lava))
        );
        assert_eq!(breath.fire_ticks, LAVA_FIRE_TICKS - 1);
        for _ in 0..9 {
            let hit = step_breath(&mut breath, false, false, true);
            assert!(hit.is_none() || hit == Some((FIRE_DAMAGE, Hazard::Fire)));
        }
        assert_eq!(
            step_breath(&mut breath, false, false, true).map(|hit| hit.0),
            Some(LAVA_DAMAGE + FIRE_DAMAGE)
        );
        step_breath(&mut breath, false, true, true);
        assert_eq!(breath.fire_ticks, 0);
        assert_eq!(step_breath(&mut breath, false, false, false), None);
    }

    #[test]
    fn a_finished_swing_counts_a_tick_early() {
        let dirt = break_time(10, None).expect("tierra");
        assert!(dirt > Duration::from_millis(200));
        assert!(!dig_complete(Duration::ZERO, dirt));
        assert!(!dig_complete(dirt / 5, dirt));
        assert!(dig_complete(dirt.saturating_sub(Duration::from_millis(50)), dirt));
        assert!(dig_complete(Duration::ZERO, Duration::ZERO));
    }

    #[test]
    fn eating_at_full_food_only_fills_saturation_up_to_the_cap() {
        let mut vitals = Vitals::FULL;
        vitals.saturation = 19.0;
        eat(&mut vitals, 4, 0.3);
        assert_eq!(vitals.food, MAX_FOOD);
        assert!((vitals.saturation - 20.0).abs() < 0.001);
    }

    #[test]
    fn eating_bread_raises_food_and_saturation() {
        let mut vitals = Vitals::FULL;
        vitals.food = 10;
        vitals.saturation = 0.0;
        eat(&mut vitals, 5, 0.6);
        assert_eq!(vitals.food, 15);
        assert!((vitals.saturation - 6.0).abs() < 0.001);
    }

    #[test]
    fn cannot_eat_at_full_food_unless_always_edible() {
        let mut vitals = Vitals::FULL;
        assert!(!can_eat(&vitals, false));
        assert!(can_eat(&vitals, true));
        vitals.food = MAX_FOOD - 1;
        assert!(can_eat(&vitals, false));
    }

    #[test]
    fn dig_speed_applies_haste_mining_fatigue_water_and_in_air() {
        let pick = Some(1052); // pico de diamante
        let base = break_time_of(1, Dig::bare(pick)).unwrap();
        let mut haste = Dig::bare(pick);
        haste.haste = Some(1); // Prisa II: x1.4
        assert!(break_time_of(1, haste).unwrap() < base);

        let mut fatigue = Dig::bare(pick);
        fatigue.mining_fatigue = Some(0); // Fatiga I: x0.3
        assert!(break_time_of(1, fatigue).unwrap() > base * 2);

        let mut in_air = Dig::bare(pick);
        in_air.in_air = true;
        assert!(break_time_of(1, in_air).unwrap() >= base * 4);

        let mut both = in_air;
        both.underwater = true;
        assert!(break_time_of(1, both).unwrap() > break_time_of(1, in_air).unwrap() * 3);
    }

    #[test]
    fn natural_regeneration_rule_and_peaceful_recovery() {
        let mut no_regen = Vitals::FULL;
        no_regen.health = 10.0;
        tick_vitals_with_rules(&mut no_regen, 80, 2, false);
        assert_eq!(no_regen.health, 10.0);

        let mut peaceful = Vitals::FULL;
        peaceful.health = 10.0;
        peaceful.food = 10;
        tick_vitals_with_rules(&mut peaceful, 20, 0, true);
        assert_eq!(peaceful.health, 11.0);
        assert_eq!(peaceful.food, 11);
    }
}
