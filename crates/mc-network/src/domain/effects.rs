//! Efectos de estado y pociones (`MobEffects`, `MobEffectInstance`, `Potions`).
//!
//! El id de cada efecto es su orden de registro en `MobEffects` de 26.3: es el que
//! viaja en `ClientboundUpdateMobEffectPacket`. El de cada poción, su orden en `Potions`.

/// Duración infinita de vanilla (`MobEffectInstance.INFINITE_DURATION`).
pub const INFINITE: i32 = -1;

/// Los 40 efectos de 26.3, en orden de registro.
pub const EFFECT_NAMES: [&str; 40] = [
    "speed",
    "slowness",
    "haste",
    "mining_fatigue",
    "strength",
    "instant_health",
    "instant_damage",
    "jump_boost",
    "nausea",
    "regeneration",
    "resistance",
    "fire_resistance",
    "water_breathing",
    "invisibility",
    "blindness",
    "night_vision",
    "hunger",
    "weakness",
    "poison",
    "wither",
    "health_boost",
    "absorption",
    "saturation",
    "glowing",
    "levitation",
    "luck",
    "unluck",
    "slow_falling",
    "conduit_power",
    "dolphins_grace",
    "bad_omen",
    "hero_of_the_village",
    "darkness",
    "trial_omen",
    "raid_omen",
    "wind_charged",
    "weaving",
    "oozing",
    "infested",
    "breath_of_the_nautilus",
];

/// Efecto por su id de registro. Solo los que el juego aplica tienen nombre propio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Effect(pub i32);

impl Effect {
    pub const SPEED: Effect = Effect(0);
    pub const SLOWNESS: Effect = Effect(1);
    pub const HASTE: Effect = Effect(2);
    pub const STRENGTH: Effect = Effect(4);
    pub const INSTANT_HEALTH: Effect = Effect(5);
    pub const INSTANT_DAMAGE: Effect = Effect(6);
    pub const REGENERATION: Effect = Effect(9);
    pub const RESISTANCE: Effect = Effect(10);
    pub const FIRE_RESISTANCE: Effect = Effect(11);
    pub const WATER_BREATHING: Effect = Effect(12);
    pub const HUNGER: Effect = Effect(16);
    pub const WEAKNESS: Effect = Effect(17);
    pub const POISON: Effect = Effect(18);
    pub const WITHER: Effect = Effect(19);
    pub const ABSORPTION: Effect = Effect(21);
    pub const SATURATION: Effect = Effect(22);

    pub fn name(self) -> Option<&'static str> {
        usize::try_from(self.0)
            .ok()
            .and_then(|index| EFFECT_NAMES.get(index).copied())
    }

    pub fn from_name(name: &str) -> Option<Effect> {
        let bare = name.strip_prefix("minecraft:").unwrap_or(name);
        EFFECT_NAMES
            .iter()
            .position(|candidate| *candidate == bare)
            .map(|index| Effect(index as i32))
    }

    /// Los instantáneos se aplican de una vez y no se quedan (`isInstantenous`).
    pub fn is_instant(self) -> bool {
        self == Self::INSTANT_HEALTH || self == Self::INSTANT_DAMAGE || self == Self::SATURATION
    }
}

/// Un efecto activo con su nivel (`amplifier`, 0 = nivel I) y los tics que le quedan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectInstance {
    pub effect: Effect,
    pub amplifier: i32,
    pub duration: i32,
    pub ambient: bool,
    pub visible: bool,
    pub show_icon: bool,
}

impl EffectInstance {
    pub fn new(effect: Effect, duration: i32, amplifier: i32) -> Self {
        Self {
            effect,
            amplifier,
            duration,
            ambient: false,
            visible: true,
            show_icon: true,
        }
    }

    fn is_infinite(&self) -> bool {
        self.duration == INFINITE
    }

    fn shorter_than(&self, other: &EffectInstance) -> bool {
        !self.is_infinite() && (self.duration < other.duration || other.is_infinite())
    }

    /// Bandera del paquete: ambiente 1, partículas 2, icono 4.
    pub fn flags(&self) -> u8 {
        u8::from(self.ambient) | (u8::from(self.visible) << 1) | (u8::from(self.show_icon) << 2)
    }
}

/// Qué hizo un tic de efectos al que los lleva.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EffectTick {
    /// Vida que recupera (Regeneración).
    pub heal: f32,
    /// Daño mágico (Veneno, que nunca mata) y de Wither, en ese orden.
    pub poison: f32,
    pub wither: f32,
    /// Cansancio por Hambre.
    pub exhaustion: f32,
    /// Efectos que se acabaron este tic (hay que avisar al cliente).
    pub expired: Vec<Effect>,
}

/// Lo que aplica un efecto instantáneo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Instant {
    Heal(f32),
    Harm(f32),
    Feed { nutrition: i32, saturation: f32 },
}

/// `HealOrHarmMobEffect` y `SaturationMobEffect` en el momento.
pub fn instant(effect: Effect, amplifier: i32) -> Option<Instant> {
    let amplifier = amplifier.clamp(0, 30);
    match effect {
        Effect::INSTANT_HEALTH => Some(Instant::Heal((4 << amplifier) as f32)),
        Effect::INSTANT_DAMAGE => Some(Instant::Harm((6 << amplifier) as f32)),
        Effect::SATURATION => Some(Instant::Feed {
            nutrition: amplifier + 1,
            saturation: 1.0,
        }),
        _ => None,
    }
}

/// Efectos activos de una criatura o jugador, por id.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActiveEffects {
    effects: Vec<EffectInstance>,
}

impl ActiveEffects {
    pub fn iter(&self) -> impl Iterator<Item = &EffectInstance> {
        self.effects.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    pub fn get(&self, effect: Effect) -> Option<&EffectInstance> {
        self.effects.iter().find(|active| active.effect == effect)
    }

    pub fn amplifier(&self, effect: Effect) -> Option<i32> {
        self.get(effect).map(|active| active.amplifier)
    }

    /// `LivingEntity.addEffect` con la regla de `MobEffectInstance.update`: gana el nivel
    /// más alto, y a igual nivel la duración más larga. Devuelve el efecto resultante si
    /// cambió algo (para avisar al cliente). Los instantáneos no se guardan.
    pub fn add(&mut self, incoming: EffectInstance) -> Option<EffectInstance> {
        if incoming.effect.is_instant() {
            return None;
        }
        match self
            .effects
            .iter_mut()
            .find(|active| active.effect == incoming.effect)
        {
            None => {
                self.effects.push(incoming);
                Some(incoming)
            }
            Some(active) => {
                let mut changed = false;
                if incoming.amplifier > active.amplifier {
                    active.amplifier = incoming.amplifier;
                    active.duration = incoming.duration;
                    changed = true;
                } else if active.shorter_than(&incoming) && incoming.amplifier == active.amplifier {
                    active.duration = incoming.duration;
                    changed = true;
                }
                if incoming.visible != active.visible || incoming.show_icon != active.show_icon {
                    active.visible = incoming.visible;
                    active.show_icon = incoming.show_icon;
                    changed = true;
                }
                changed.then_some(*active)
            }
        }
    }

    pub fn remove(&mut self, effect: Effect) -> bool {
        let before = self.effects.len();
        self.effects.retain(|active| active.effect != effect);
        before != self.effects.len()
    }

    /// Quita todos (beber leche, morir). Devuelve los que había.
    pub fn clear(&mut self) -> Vec<Effect> {
        self.effects.drain(..).map(|active| active.effect).collect()
    }

    /// Un tic de `MobEffectInstance.tickServer` para cada efecto. `health` es la vida
    /// actual: el veneno no baja de 1. `absorption` es la que queda: sin ella la
    /// Absorción se acaba.
    pub fn tick(&mut self, health: f32, max_health: f32, absorption: f32) -> EffectTick {
        let mut out = EffectTick::default();
        let mut health = health;
        for active in &mut self.effects {
            // Vanilla mira el intervalo con los tics que quedan antes de bajarlos.
            let count = active.duration;
            let amplifier = active.amplifier.clamp(0, 31);
            let every = |base: i32| {
                let interval = base >> amplifier;
                interval <= 0 || active.is_infinite() || count % interval == 0
            };
            let mut keep = true;
            match active.effect {
                Effect::REGENERATION if every(50) => {
                    if health < max_health {
                        out.heal += 1.0;
                        health = (health + 1.0).min(max_health);
                    }
                }
                Effect::POISON if every(25) => {
                    if health > 1.0 {
                        out.poison += 1.0;
                        health -= 1.0;
                    }
                }
                Effect::WITHER if every(40) => {
                    out.wither += 1.0;
                    health -= 1.0;
                }
                Effect::HUNGER => out.exhaustion += 0.005 * (amplifier + 1) as f32,
                Effect::ABSORPTION => keep = absorption > 0.0,
                _ => {}
            }
            if !active.is_infinite() {
                active.duration -= 1;
            }
            if !keep || (!active.is_infinite() && active.duration <= 0) {
                out.expired.push(active.effect);
            }
        }
        self.effects
            .retain(|active| !out.expired.contains(&active.effect));
        out
    }

    /// Daño extra al pegar: Fuerza +3 por nivel y Debilidad −4 por nivel (`ATTACK_DAMAGE`).
    pub fn attack_bonus(&self) -> f32 {
        let strength = self
            .amplifier(Effect::STRENGTH)
            .map_or(0, |amp| 3 * (amp + 1));
        let weakness = self
            .amplifier(Effect::WEAKNESS)
            .map_or(0, |amp| 4 * (amp + 1));
        (strength - weakness) as f32
    }

    /// Absorción que da al empezar (`AbsorptionMobEffect.onEffectStarted`).
    pub fn absorption_on_start(amplifier: i32) -> f32 {
        4.0 * (1 + amplifier) as f32
    }
}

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
}
