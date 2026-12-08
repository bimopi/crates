//! Criaturas: tipos, estadísticas de vanilla, estado de cada una y los paquetes que
//! las muestran. La IA está en `ai`, el cuerpo (gravedad y choques) en `body` y la
//! regla de aparición en `spawning`; el mundo las mueve en `world_state/creatures.rs`.

pub mod ai;

use std::sync::OnceLock;

use super::combat::packets::{CombatPacket, DataValue, SoundSource};
use super::combat::rules::HurtCooldown;
use super::{ClientboundPacket, Uuid};
pub mod body;
pub mod path;
pub mod spawning;

/// Máximo de criaturas pasivas de aparición natural en todo el mundo.
pub const MAX_MOBS: usize = 20;
/// Tope de monstruos naturales por jugador conectado, y en total (`MobCategory.MONSTER` 70).
pub const MONSTERS_PER_PLAYER: usize = 35;
pub const MAX_MONSTERS: usize = 70;
/// Probabilidad por tic de intentar un spawn (unos 0,4 intentos por segundo).
pub const SPAWN_CHANCE: f64 = 0.02;
/// Intentos de monstruo por tic (en la oscuridad casi todos fallan por la luz).
pub const MONSTER_SPAWN_CHANCE: f64 = 0.25;
/// Distancia horizontal del spawn respecto al jugador más cercano, en bloques.
pub const SPAWN_MIN_DISTANCE: f64 = 24.0;
pub const SPAWN_MAX_DISTANCE: f64 = 48.0;
/// Una criatura que queda más lejos que esto de todos los jugadores desaparece.
pub const DESPAWN_DISTANCE: f64 = 96.0;
/// Más allá de esto un monstruo puede desaparecer al azar (`MobCategory.noDespawnDistance`).
pub const RANDOM_DESPAWN_DISTANCE: f64 = 32.0;
/// Probabilidad por tic de esa desaparición al azar (1/800 en vanilla).
pub const RANDOM_DESPAWN_CHANCE: f64 = 1.0 / 800.0;
/// Probabilidad por tic de que una criatura quieta elija a dónde andar.
pub const WANDER_CHANCE: f64 = 0.01;
/// Radio del paseo elegido, en bloques.
pub const WANDER_RADIUS: f64 = 6.0;
/// Bloques por tic al andar: un paso de cada 20 tics, como una vaca.
pub const WALK_SPEED: f64 = 0.05;
/// Tics quieta entre paseos, y tics de pausa si el siguiente paso sería un precipicio o un muro.
pub const IDLE_MIN_TICKS: u32 = 40;
pub const IDLE_MAX_TICKS: u32 = 160;
pub const BLOCKED_PAUSE_TICKS: u32 = 20;
/// Tics que dura la animación de muerte antes de quitar la entidad (`LivingEntity.tickDeath`).
pub const DEATH_TICKS: u32 = 20;
/// Edad de una cría al nacer y espera tras criar (`AgeableMob`).
pub const BABY_AGE: i32 = -24_000;
pub const BREED_COOLDOWN: i32 = 6_000;
/// Tics enamorada tras comer (`Animal.setInLove`).
pub const LOVE_TICKS: u32 = 600;
/// Tics que dura el pánico tras un golpe.
pub const PANIC_TICKS: u32 = 100;
/// Tics que una criatura recuerda al jugador que la golpeó (`lastHurtByPlayerMemoryTime`).
pub const PLAYER_MEMORY_TICKS: u32 = 100;

/// Comportamiento ante los jugadores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Temper {
    /// Huye si la golpean.
    Passive,
    /// Ataca al jugador vulnerable que ve.
    Hostile,
    /// Solo ataca si se la provoca (araña de día, enderman al mirarlo).
    Neutral,
}

/// Lo que da una criatura al morir a manos de un jugador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XpReward {
    /// Monstruos: 5 (`Monster.XP_REWARD_MEDIUM`).
    Fixed(i32),
    /// Animales: 1 + nextInt(3).
    Animal,
}

/// Estadísticas de vanilla de cada criatura (`createAttributes`, `EntityTypes`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KindStats {
    pub max_health: f32,
    pub attack_damage: f32,
    /// `Attributes.MOVEMENT_SPEED`.
    pub speed: f64,
    pub follow_range: f64,
    pub armor: f32,
    pub width: f64,
    pub height: f64,
    pub temper: Temper,
    pub burns_in_daylight: bool,
    pub xp: XpReward,
    /// Multiplicador de velocidad del pánico (`PanicGoal`).
    pub panic_speed: f64,
    pub sounds: MobSounds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MobSounds {
    pub ambient: &'static str,
    pub source: SoundSource,
}

/// Criaturas. Los ids son los del registro de tipos de entidad de 26.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MobKind {
    Cow,
    Pig,
    Sheep,
    Chicken,
    Zombie,
    Skeleton,
    Spider,
    Creeper,
    Enderman,
    Shulker,
    Endermite,
}

impl MobKind {
    pub const ALL: [MobKind; 11] = [
        MobKind::Cow,
        MobKind::Pig,
        MobKind::Sheep,
        MobKind::Chicken,
        MobKind::Zombie,
        MobKind::Skeleton,
        MobKind::Spider,
        MobKind::Creeper,
        MobKind::Enderman,
        MobKind::Shulker,
        MobKind::Endermite,
    ];
    /// Las que aparecen solas en la llanura de día.
    pub const PASSIVE: [MobKind; 4] =
        [MobKind::Cow, MobKind::Pig, MobKind::Sheep, MobKind::Chicken];
    /// `#sensitive_to_smite`: de las criaturas de este servidor, zombi y esqueleto.
    pub fn sensitive_to_smite(self) -> bool {
        matches!(self, Self::Zombie | Self::Skeleton)
    }

    /// `#sensitive_to_bane_of_arthropods`: la araña y el endermite.
    pub fn sensitive_to_bane(self) -> bool {
        matches!(self, Self::Spider | Self::Endermite)
    }

    /// `#sensitive_to_impaling` (acuáticos). Ninguna lo es.
    /// Empalar no mira si el objetivo está en el agua.
    pub fn sensitive_to_impaling(self) -> bool {
        let _ = self;
        false
    }

    /// Monstruos del Overworld con su peso de aparición (`MobSpawnSettings` por defecto).
    pub const MONSTERS: [(MobKind, u32); 5] = [
        (MobKind::Spider, 100),
        (MobKind::Zombie, 95),
        (MobKind::Skeleton, 100),
        (MobKind::Creeper, 100),
        (MobKind::Enderman, 10),
    ];

    pub fn entity_type(self) -> i32 {
        match self {
            MobKind::Cow => 30,
            MobKind::Pig => 101,
            MobKind::Sheep => 114,
            MobKind::Chicken => 26,
            MobKind::Zombie => 154,
            MobKind::Skeleton => 118,
            MobKind::Spider => 127,
            MobKind::Creeper => 32,
            MobKind::Enderman => 42,
            MobKind::Shulker => 115,
            MobKind::Endermite => 43,
        }
    }

    /// Id del huevo de aparición de esta criatura en el registro de objetos de 26.3.
    pub fn spawn_egg(self) -> i32 {
        static EGGS: OnceLock<Vec<i32>> = OnceLock::new();
        let eggs = EGGS.get_or_init(|| {
            MobKind::ALL
                .iter()
                .map(|kind| {
                    mc_registry::domain::item_registry::item_id(&format!(
                        "{}_spawn_egg",
                        kind.name()
                    ))
                    .unwrap_or(-1)
                })
                .collect()
        });
        eggs[self as usize]
    }

    pub fn from_spawn_egg(item_id: i32) -> Option<MobKind> {
        MobKind::ALL
            .into_iter()
            .find(|kind| kind.spawn_egg() == item_id)
    }

    pub fn name(self) -> &'static str {
        match self {
            MobKind::Cow => "cow",
            MobKind::Pig => "pig",
            MobKind::Sheep => "sheep",
            MobKind::Chicken => "chicken",
            MobKind::Zombie => "zombie",
            MobKind::Skeleton => "skeleton",
            MobKind::Spider => "spider",
            MobKind::Creeper => "creeper",
            MobKind::Enderman => "enderman",
            MobKind::Shulker => "shulker",
            MobKind::Endermite => "endermite",
        }
    }

    pub fn from_name(name: &str) -> Option<MobKind> {
        let bare = name.strip_prefix("minecraft:").unwrap_or(name);
        MobKind::ALL.into_iter().find(|kind| kind.name() == bare)
    }

    pub fn is_monster(self) -> bool {
        self.stats().temper != Temper::Passive
    }

    /// Las crías existen para los animales de granja.
    pub fn can_breed(self) -> bool {
        !self.is_monster()
    }

    pub fn stats(self) -> &'static KindStats {
        const fn passive(
            max_health: f32,
            speed: f64,
            width: f64,
            height: f64,
            panic: f64,
            ambient: &'static str,
        ) -> KindStats {
            KindStats {
                max_health,
                attack_damage: 0.0,
                speed,
                follow_range: 16.0,
                armor: 0.0,
                width,
                height,
                temper: Temper::Passive,
                burns_in_daylight: false,
                xp: XpReward::Animal,
                panic_speed: panic,
                sounds: MobSounds {
                    ambient,
                    source: SoundSource::Neutral,
                },
            }
        }
        #[allow(clippy::too_many_arguments)]
        const fn monster(
            max_health: f32,
            attack_damage: f32,
            speed: f64,
            follow_range: f64,
            width: f64,
            height: f64,
            temper: Temper,
            burns: bool,
            ambient: &'static str,
        ) -> KindStats {
            KindStats {
                max_health,
                attack_damage,
                speed,
                follow_range,
                armor: 0.0,
                width,
                height,
                temper,
                burns_in_daylight: burns,
                xp: XpReward::Fixed(5),
                panic_speed: 1.0,
                sounds: MobSounds {
                    ambient,
                    source: SoundSource::Hostile,
                },
            }
        }
        const COW: KindStats = passive(10.0, 0.2, 0.9, 1.4, 2.0, "minecraft:entity.cow.ambient");
        const PIG: KindStats = passive(10.0, 0.25, 0.9, 0.9, 1.25, "minecraft:entity.pig.ambient");
        const SHEEP: KindStats =
            passive(8.0, 0.23, 0.9, 1.3, 1.25, "minecraft:entity.sheep.ambient");
        const CHICKEN: KindStats =
            passive(4.0, 0.25, 0.4, 0.7, 1.4, "minecraft:entity.chicken.ambient");
        const ZOMBIE: KindStats = KindStats {
            armor: 2.0,
            ..monster(
                20.0,
                3.0,
                0.23,
                35.0,
                0.6,
                1.95,
                Temper::Hostile,
                true,
                "minecraft:entity.zombie.ambient",
            )
        };
        const SKELETON: KindStats = monster(
            20.0,
            2.0,
            0.25,
            16.0,
            0.6,
            1.99,
            Temper::Hostile,
            true,
            "minecraft:entity.skeleton.ambient",
        );
        const SPIDER: KindStats = monster(
            16.0,
            2.0,
            0.3,
            16.0,
            1.4,
            0.9,
            Temper::Hostile,
            false,
            "minecraft:entity.spider.ambient",
        );
        const CREEPER: KindStats =
            monster(20.0, 2.0, 0.25, 16.0, 0.6, 1.7, Temper::Hostile, false, "");
        const ENDERMAN: KindStats = monster(
            40.0,
            7.0,
            0.3,
            64.0,
            0.6,
            2.9,
            Temper::Neutral,
            false,
            "minecraft:entity.enderman.ambient",
        );
        const SHULKER: KindStats = monster(
            30.0,
            0.0,
            0.0,
            16.0,
            1.0,
            1.0,
            Temper::Hostile,
            false,
            "minecraft:entity.shulker.ambient",
        );
        const ENDERMITE: KindStats = KindStats {
            xp: XpReward::Fixed(3),
            ..monster(
                8.0,
                2.0,
                0.25,
                16.0,
                0.4,
                0.3,
                Temper::Hostile,
                false,
                "minecraft:entity.endermite.ambient",
            )
        };
        match self {
            MobKind::Cow => &COW,
            MobKind::Pig => &PIG,
            MobKind::Sheep => &SHEEP,
            MobKind::Chicken => &CHICKEN,
            MobKind::Zombie => &ZOMBIE,
            MobKind::Skeleton => &SKELETON,
            MobKind::Spider => &SPIDER,
            MobKind::Creeper => &CREEPER,
            MobKind::Enderman => &ENDERMAN,
            MobKind::Shulker => &SHULKER,
            MobKind::Endermite => &ENDERMITE,
        }
    }

    /// Objetos con los que se enamora (`#minecraft:<tipo>_food`).
    pub fn breeding_food(self) -> &'static [&'static str] {
        match self {
            MobKind::Cow | MobKind::Sheep => &["wheat"],
            MobKind::Pig => &["carrot", "potato", "beetroot"],
            MobKind::Chicken => &[
                "wheat_seeds",
                "melon_seeds",
                "pumpkin_seeds",
                "beetroot_seeds",
                "torchflower_seeds",
                "pitcher_pod",
            ],
            _ => &[],
        }
    }

    pub fn eats(self, item_id: i32) -> bool {
        self.breeding_food()
            .iter()
            .any(|name| mc_registry::domain::item_registry::item_id(name) == Some(item_id))
    }

    /// Tabla de botín de vanilla (`minecraft:entities/<tipo>`).
    pub fn loot_table(self) -> String {
        format!("minecraft:entities/{}", self.name())
    }
}

/// Quién causó el último daño, para el botín y la experiencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blame {
    pub player: i32,
    /// Tics que aún cuenta como muerte a manos del jugador.
    pub ticks: u32,
}
include!("new_to_a_mob_box_is.rs");
