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
    pub const MINING_FATIGUE: Effect = Effect(3);
    pub const STRENGTH: Effect = Effect(4);
    pub const INSTANT_HEALTH: Effect = Effect(5);
    pub const INSTANT_DAMAGE: Effect = Effect(6);
    pub const JUMP_BOOST: Effect = Effect(7);
    pub const REGENERATION: Effect = Effect(9);
    pub const RESISTANCE: Effect = Effect(10);
    pub const FIRE_RESISTANCE: Effect = Effect(11);
    pub const WATER_BREATHING: Effect = Effect(12);
    pub const BLINDNESS: Effect = Effect(14);
    pub const HUNGER: Effect = Effect(16);
    pub const WEAKNESS: Effect = Effect(17);
    pub const POISON: Effect = Effect(18);
    pub const WITHER: Effect = Effect(19);
    pub const ABSORPTION: Effect = Effect(21);
    pub const SATURATION: Effect = Effect(22);
    pub const LEVITATION: Effect = Effect(24);
    pub const SLOW_FALLING: Effect = Effect(27);
    pub const CONDUIT_POWER: Effect = Effect(28);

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
    /// Contador para los efectos infinitos (`MobEffectInstance.INFINITE_DURATION`),
    /// evitando que Regeneración/Veneno/Wither infinitos se disparen cada tic.
    tick_count: i32,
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
        let clock = self.tick_count;
        self.tick_count = self.tick_count.wrapping_add(1);
        for active in &mut self.effects {
            // Vanilla mira el intervalo con los tics que quedan antes de bajarlos.
            // Si la duración es infinita, usa el contador interno para mantener el mismo ritmo.
            let count = if active.is_infinite() {
                clock
            } else {
                active.duration
            };
            let amplifier = active.amplifier.clamp(0, 31);
            let every = |base: i32| {
                let interval = base >> amplifier;
                interval <= 0 || count.rem_euclid(interval) == 0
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
include!("effects/potion_effects_to_absorption_ends_when_its.rs");
