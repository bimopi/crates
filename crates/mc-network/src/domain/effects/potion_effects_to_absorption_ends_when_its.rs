
/// Efectos de cada poción de 26.3: (efecto, duración en tics, nivel).
pub fn potion_effects(potion: i32) -> Vec<EffectInstance> {
    let make = |list: &[(Effect, i32, i32)]| {
        list.iter()
            .map(|&(effect, duration, amplifier)| EffectInstance::new(effect, duration, amplifier))
            .collect()
    };
    let night_vision = Effect(15);
    let invisibility = Effect(13);
    let jump = Effect(7);
    let luck = Effect(25);
    let slow_falling = Effect(27);
    match potion {
        4 => make(&[(night_vision, 3600, 0)]),
        5 => make(&[(night_vision, 9600, 0)]),
        6 => make(&[(invisibility, 3600, 0)]),
        7 => make(&[(invisibility, 9600, 0)]),
        8 => make(&[(jump, 3600, 0)]),
        9 => make(&[(jump, 9600, 0)]),
        10 => make(&[(jump, 1800, 1)]),
        11 => make(&[(Effect::FIRE_RESISTANCE, 3600, 0)]),
        12 => make(&[(Effect::FIRE_RESISTANCE, 9600, 0)]),
        13 => make(&[(Effect::SPEED, 3600, 0)]),
        14 => make(&[(Effect::SPEED, 9600, 0)]),
        15 => make(&[(Effect::SPEED, 1800, 1)]),
        16 => make(&[(Effect::SLOWNESS, 1800, 0)]),
        17 => make(&[(Effect::SLOWNESS, 4800, 0)]),
        18 => make(&[(Effect::SLOWNESS, 400, 3)]),
        19 => make(&[(Effect::SLOWNESS, 400, 3), (Effect::RESISTANCE, 400, 2)]),
        20 => make(&[(Effect::SLOWNESS, 800, 3), (Effect::RESISTANCE, 800, 2)]),
        21 => make(&[(Effect::SLOWNESS, 400, 5), (Effect::RESISTANCE, 400, 3)]),
        22 => make(&[(Effect::WATER_BREATHING, 3600, 0)]),
        23 => make(&[(Effect::WATER_BREATHING, 9600, 0)]),
        24 => make(&[(Effect::INSTANT_HEALTH, 1, 0)]),
        25 => make(&[(Effect::INSTANT_HEALTH, 1, 1)]),
        26 => make(&[(Effect::INSTANT_DAMAGE, 1, 0)]),
        27 => make(&[(Effect::INSTANT_DAMAGE, 1, 1)]),
        28 => make(&[(Effect::POISON, 900, 0)]),
        29 => make(&[(Effect::POISON, 1800, 0)]),
        30 => make(&[(Effect::POISON, 432, 1)]),
        31 => make(&[(Effect::REGENERATION, 900, 0)]),
        32 => make(&[(Effect::REGENERATION, 1800, 0)]),
        33 => make(&[(Effect::REGENERATION, 450, 1)]),
        34 => make(&[(Effect::STRENGTH, 3600, 0)]),
        35 => make(&[(Effect::STRENGTH, 9600, 0)]),
        36 => make(&[(Effect::STRENGTH, 1800, 1)]),
        37 => make(&[(Effect::WEAKNESS, 1800, 0)]),
        38 => make(&[(Effect::WEAKNESS, 4800, 0)]),
        39 => make(&[(luck, 6000, 0)]),
        40 => make(&[(slow_falling, 1800, 0)]),
        41 => make(&[(slow_falling, 4800, 0)]),
        42 => make(&[(Effect(35), 3600, 0)]),
        43 => make(&[(Effect(36), 3600, 0)]),
        44 => make(&[(Effect(37), 3600, 0)]),
        45 => make(&[(Effect(38), 3600, 0)]),
        _ => Vec::new(),
    }
}

/// Nombres de las 46 pociones de 26.3 en orden de registro (`Potions`).
pub const POTION_NAMES: [&str; 46] = [
    "water",
    "mundane",
    "thick",
    "awkward",
    "night_vision",
    "long_night_vision",
    "invisibility",
    "long_invisibility",
    "leaping",
    "long_leaping",
    "strong_leaping",
    "fire_resistance",
    "long_fire_resistance",
    "swiftness",
    "long_swiftness",
    "strong_swiftness",
    "slowness",
    "long_slowness",
    "strong_slowness",
    "turtle_master",
    "long_turtle_master",
    "strong_turtle_master",
    "water_breathing",
    "long_water_breathing",
    "healing",
    "strong_healing",
    "harming",
    "strong_harming",
    "poison",
    "long_poison",
    "strong_poison",
    "regeneration",
    "long_regeneration",
    "strong_regeneration",
    "strength",
    "long_strength",
    "strong_strength",
    "weakness",
    "long_weakness",
    "luck",
    "slow_falling",
    "long_slow_falling",
    "wind_charged",
    "weaving",
    "oozing",
    "infested",
];

/// Id de una poción por nombre (`minecraft:strong_healing` o `strong_healing`).
pub fn potion_id(name: &str) -> Option<i32> {
    let bare = name.strip_prefix("minecraft:").unwrap_or(name);
    POTION_NAMES
        .iter()
        .position(|candidate| *candidate == bare)
        .map(|index| index as i32)
}

/// Tics que se tarda en beber una poción (`PotionItem`: 32).
pub const DRINK_TICKS: u32 = 32;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_ids_follow_the_registry() {
        assert_eq!(
            Effect::from_name("minecraft:regeneration"),
            Some(Effect::REGENERATION)
        );
        assert_eq!(Effect::POISON.name(), Some("poison"));
        assert_eq!(Effect(39).name(), Some("breath_of_the_nautilus"));
        assert_eq!(potion_id("strong_healing"), Some(25));
        assert_eq!(potion_effects(25)[0].effect, Effect::INSTANT_HEALTH);
        assert_eq!(potion_effects(21).len(), 2);
        assert!(potion_effects(0).is_empty());
    }

    #[test]
    fn regeneration_heals_every_fifty_ticks_at_level_one() {
        let mut effects = ActiveEffects::default();
        effects.add(EffectInstance::new(Effect::REGENERATION, 100, 0));
        let mut healed = 0.0;
        for _ in 0..100 {
            healed += effects.tick(10.0, 20.0, 0.0).heal;
        }
        assert_eq!(healed, 2.0);
        assert!(effects.is_empty(), "se acabó");
        // Nivel II: cada 25 tics.
        effects.add(EffectInstance::new(Effect::REGENERATION, 100, 1));
        let healed: f32 = (0..100).map(|_| effects.tick(10.0, 20.0, 0.0).heal).sum();
        assert_eq!(healed, 4.0);
    }

    #[test]
    fn poison_never_kills_and_wither_does_damage() {
        let mut effects = ActiveEffects::default();
        effects.add(EffectInstance::new(Effect::POISON, 900, 0));
        let at_one = (0..100)
            .map(|_| effects.tick(1.0, 20.0, 0.0).poison)
            .sum::<f32>();
        assert_eq!(at_one, 0.0);
        let mut effects = ActiveEffects::default();
        effects.add(EffectInstance::new(Effect::WITHER, 80, 0));
        let total: f32 = (0..80).map(|_| effects.tick(20.0, 20.0, 0.0).wither).sum();
        assert_eq!(total, 2.0);
    }

    #[test]
    fn a_stronger_effect_replaces_and_a_longer_equal_one_extends() {
        let mut effects = ActiveEffects::default();
        assert!(effects
            .add(EffectInstance::new(Effect::STRENGTH, 100, 0))
            .is_some());
        assert!(effects
            .add(EffectInstance::new(Effect::STRENGTH, 50, 0))
            .is_none());
        assert_eq!(effects.get(Effect::STRENGTH).unwrap().duration, 100);
        effects.add(EffectInstance::new(Effect::STRENGTH, 300, 0));
        assert_eq!(effects.get(Effect::STRENGTH).unwrap().duration, 300);
        effects.add(EffectInstance::new(Effect::STRENGTH, 20, 1));
        assert_eq!(effects.amplifier(Effect::STRENGTH), Some(1));
        assert_eq!(effects.attack_bonus(), 6.0);
        effects.add(EffectInstance::new(Effect::WEAKNESS, 20, 0));
        assert_eq!(effects.attack_bonus(), 2.0);
        assert!(effects
            .add(EffectInstance::new(Effect::INSTANT_HEALTH, 1, 0))
            .is_none());
    }

    #[test]
    fn instant_effects_heal_and_harm_by_level() {
        assert_eq!(instant(Effect::INSTANT_HEALTH, 0), Some(Instant::Heal(4.0)));
        assert_eq!(instant(Effect::INSTANT_HEALTH, 1), Some(Instant::Heal(8.0)));
        assert_eq!(
            instant(Effect::INSTANT_DAMAGE, 1),
            Some(Instant::Harm(12.0))
        );
        assert_eq!(instant(Effect::POISON, 0), None);
    }

    #[test]
    fn absorption_ends_when_its_hearts_are_gone() {
        let mut effects = ActiveEffects::default();
        effects.add(EffectInstance::new(Effect::ABSORPTION, 2400, 0));
        assert!(effects.tick(20.0, 20.0, 4.0).expired.is_empty());
        assert_eq!(
            effects.tick(20.0, 20.0, 0.0).expired,
            vec![Effect::ABSORPTION]
        );
        assert_eq!(ActiveEffects::absorption_on_start(1), 8.0);
    }

    #[test]
    fn infinite_regeneration_ticks_at_its_interval_not_every_tick() {
        let mut effects = ActiveEffects::default();
        effects.add(EffectInstance::new(Effect::REGENERATION, INFINITE, 0));
        let mut healed = 0.0;
        for _ in 0..100 {
            healed += effects.tick(10.0, 20.0, 0.0).heal;
        }
        // Regeneración I cura 1 cada 50 tics → exactamente 2 en 100 tics (antes 100).
        assert_eq!(healed, 2.0);
    }
}
