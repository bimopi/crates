//! Criaturas: tipos, estadísticas de vanilla, estado de cada una y los paquetes que
//! las muestran. La IA está en `ai`, el cuerpo (gravedad y choques) en `body` y la
//! regla de aparición en `spawning`; el mundo las mueve en `world_state/creatures.rs`.

pub mod ai;
pub mod body;
pub mod path;
pub mod spawning;

use std::sync::OnceLock;

use super::combat::packets::{CombatPacket, DataValue, SoundSource};
use super::combat::rules::HurtCooldown;
use super::{ClientboundPacket, Uuid};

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
}

impl MobKind {
    pub const ALL: [MobKind; 9] = [
        MobKind::Cow,
        MobKind::Pig,
        MobKind::Sheep,
        MobKind::Chicken,
        MobKind::Zombie,
        MobKind::Skeleton,
        MobKind::Spider,
        MobKind::Creeper,
        MobKind::Enderman,
    ];
    /// Las que aparecen solas en la llanura de día.
    pub const PASSIVE: [MobKind; 4] =
        [MobKind::Cow, MobKind::Pig, MobKind::Sheep, MobKind::Chicken];
    /// `#sensitive_to_smite`: de las criaturas de este servidor, zombi y esqueleto.
    pub fn sensitive_to_smite(self) -> bool {
        matches!(self, Self::Zombie | Self::Skeleton)
    }

    /// `#sensitive_to_bane_of_arthropods`: la araña.
    pub fn sensitive_to_bane(self) -> bool {
        matches!(self, Self::Spider)
    }

    /// `#sensitive_to_impaling` (acuáticos). Ninguna de las nueve lo es.
    /// Empalar no mira si el objetivo está en el agua.
    pub fn sensitive_to_impaling(self) -> bool {
        match self {
            Self::Cow
            | Self::Pig
            | Self::Sheep
            | Self::Chicken
            | Self::Zombie
            | Self::Skeleton
            | Self::Spider
            | Self::Creeper
            | Self::Enderman => false,
        }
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

/// Una criatura viva. El cliente solo ve la posición, el giro y unos datos sueltos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mob {
    pub entity_id: i32,
    pub kind: MobKind,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    /// Las criaturas de huevo no cuentan para el tope de spawn natural y no se
    /// quitan por distancia: se quedan hasta `/mobs clear` o hasta reiniciar.
    pub persistent: bool,
    pub health: f32,
    pub velocity: (f64, f64, f64),
    pub on_ground: bool,
    pub hurt: HurtCooldown,
    /// Jugador al que persigue (id de entidad).
    pub target: Option<i32>,
    /// Jugador que la provocó: la araña de día y el enderman lo persiguen.
    pub provoked_by: Option<i32>,
    pub blame: Option<Blame>,
    pub attack_cooldown: u32,
    pub panic_ticks: u32,
    /// Hinchazón del creeper: 0..=30; al llegar al máximo explota.
    pub swell: i32,
    pub fire_ticks: i32,
    /// Edad: negativa en una cría, positiva mientras espera para volver a criar.
    pub age: i32,
    pub love_ticks: u32,
    /// Tics para el siguiente huevo de gallina.
    pub egg_ticks: u32,
    /// Tics desde que murió (`Some`) hasta que se quita.
    pub dying: Option<u32>,
    pub(super) wander: Option<(f64, f64)>,
    pub(super) wander_jump_origin: Option<(f64, f64)>,
    pub(super) idle_ticks: u32,
    /// Chocó al andar: salta en el siguiente tic.
    pub(super) jump: bool,
    /// Distancia de caída acumulada, en bloques (`fallDistance`).
    pub(super) fall_distance: f32,
    /// Aire que le queda, en tics. 300 es la reserva llena.
    pub(super) air: i32,
    /// Siguiente casilla del rodeo, y tics que se sigue sin recalcular.
    pub(super) route: Option<(i32, i32)>,
    pub(super) route_ttl: u8,
}

impl Mob {
    pub fn new(entity_id: i32, kind: MobKind, x: f64, y: f64, z: f64) -> Self {
        Self {
            entity_id,
            kind,
            x,
            y,
            z,
            yaw: 0.0,
            persistent: false,
            health: kind.stats().max_health,
            velocity: (0.0, 0.0, 0.0),
            on_ground: true,
            hurt: HurtCooldown::default(),
            target: None,
            provoked_by: None,
            blame: None,
            attack_cooldown: 0,
            panic_ticks: 0,
            swell: 0,
            fire_ticks: 0,
            age: 0,
            love_ticks: 0,
            egg_ticks: 6_000,
            dying: None,
            wander: None,
            wander_jump_origin: None,
            idle_ticks: 0,
            jump: false,
            fall_distance: 0.0,
            air: super::survival::MAX_AIR,
            route: None,
            route_ttl: 0,
        }
    }

    pub fn uuid(&self) -> Uuid {
        mob_uuid(self.entity_id)
    }

    pub fn is_baby(&self) -> bool {
        self.age < 0
    }

    pub fn is_alive(&self) -> bool {
        self.dying.is_none()
    }

    /// Tamaño de su caja: las crías miden la mitad.
    pub fn size(&self) -> (f64, f64) {
        let stats = self.kind.stats();
        let scale = if self.is_baby() { 0.5 } else { 1.0 };
        (stats.width * scale, stats.height * scale)
    }

    /// ¿La caja de la criatura está a menos de `reach` del punto `at`?
    pub fn within(&self, at: (f64, f64, f64), reach: f64) -> bool {
        let (width, height) = self.size();
        let half = width / 2.0;
        let dx = (at.0 - self.x).abs() - half;
        let dz = (at.2 - self.z).abs() - half;
        let dy = if at.1 < self.y {
            self.y - at.1
        } else if at.1 > self.y + height {
            at.1 - self.y - height
        } else {
            0.0
        };
        let (dx, dz) = (dx.max(0.0), dz.max(0.0));
        dx * dx + dy * dy + dz * dz <= reach * reach
    }

    /// Centro de la caja, para el sonido y las partículas.
    pub fn center(&self) -> (f64, f64, f64) {
        (self.x, self.y + self.size().1 / 2.0, self.z)
    }
}

/// UUID de una criatura, con el prefijo `0xC000` para distinguirla de otras entidades.
pub fn mob_uuid(entity_id: i32) -> Uuid {
    Uuid::from_u128(0xC000_0000_0000_0000 | u128::from(entity_id as u32))
}

/// Paquete que hace aparecer una criatura en el cliente.
pub fn add_packet(mob: &Mob) -> ClientboundPacket {
    ClientboundPacket::AddEntity {
        entity_id: mob.entity_id,
        uuid: mob.uuid(),
        entity_type: mob.kind.entity_type(),
        x: mob.x,
        y: mob.y,
        z: mob.z,
        data: 0,
    }
}

/// Posición y giro de una criatura, para que el cliente la mueva.
pub fn sync_packet(mob: &Mob) -> ClientboundPacket {
    ClientboundPacket::SyncEntityPosition {
        entity_id: mob.entity_id,
        x: mob.x,
        y: mob.y,
        z: mob.z,
        yaw: mob.yaw,
        pitch: 0.0,
        on_ground: mob.on_ground,
    }
}

/// Índices de los datos sincronizados que se mandan (`SynchedEntityData` de 26.3).
pub const DATA_HEALTH: u8 = 9;
pub const DATA_BABY: u8 = 16;
pub const DATA_CREEPER_SWELL_DIR: u8 = 16;
pub const DATA_CREEPER_IGNITED: u8 = 18;
pub const DATA_SHARED_FLAGS: u8 = 0;
/// Bandera de `DATA_SHARED_FLAGS_ID`: ardiendo.
pub const FLAG_ON_FIRE: u8 = 0x01;

/// Datos que el cliente necesita al ver la criatura por primera vez (cría, fuego).
pub fn data_packet(mob: &Mob) -> Option<ClientboundPacket> {
    let mut values = Vec::new();
    if mob.kind.can_breed() && mob.is_baby() {
        values.push((DATA_BABY, DataValue::Bool(true)));
    }
    if mob.fire_ticks > 0 {
        values.push((DATA_SHARED_FLAGS, DataValue::Byte(FLAG_ON_FIRE)));
    }
    if values.is_empty() {
        return None;
    }
    Some(ClientboundPacket::Combat(CombatPacket::EntityData {
        entity_id: mob.entity_id,
        values,
    }))
}

/// Resumen de las criaturas para `/mobs`: cuántas hay, cuál chunk tiene más y lo que
/// cuesta un tic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobStats {
    pub total: usize,
    pub persistent: usize,
    /// Chunk con más criaturas y cuántas tiene, si hay alguna.
    pub busiest_chunk: Option<((i32, i32), usize)>,
    pub tick_micros: u64,
}

/// Un jugador tal como lo ve la IA de las criaturas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobTarget {
    pub entity_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    /// En supervivencia y vivo: se le puede atacar.
    pub vulnerable: bool,
}

impl MobTarget {
    /// Solo la posición en el plano: para los tests y las llamadas antiguas.
    pub fn bystander(x: f64, z: f64) -> Self {
        Self {
            entity_id: -1,
            x,
            y: f64::NAN,
            z,
            yaw: 0.0,
            pitch: 0.0,
            vulnerable: false,
        }
    }

    pub fn position(&self) -> (f64, f64, f64) {
        (self.x, self.y, self.z)
    }
}

/// Golpe de una criatura a un jugador: lo aplica la sesión del jugador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobAttack {
    pub mob_id: i32,
    pub kind: MobKind,
    pub target: i32,
    pub damage: f32,
    pub from: (f64, f64, f64),
}

/// Explosión de un creeper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobExplosion {
    pub mob_id: i32,
    pub center: (f64, f64, f64),
    pub radius: f32,
}

/// Una criatura que acaba de morir, con lo necesario para su botín.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobDeath {
    pub mob: Mob,
    /// Jugador que la mató (o la golpeó en los últimos 5 s).
    pub killer: Option<i32>,
}

/// Lo que hizo un tic de criaturas, para anunciarlo a los clientes.
#[derive(Debug, Default, Clone)]
pub struct MobEvents {
    pub added: Vec<Mob>,
    pub removed: Vec<i32>,
    pub moved: Vec<Mob>,
    pub attacks: Vec<MobAttack>,
    pub explosions: Vec<MobExplosion>,
    /// Criaturas heridas este tic por el entorno (sol, explosión): `(id, tipo de daño)`.
    pub hurt: Vec<(i32, super::combat::damage::DamageKind)>,
    pub deaths: Vec<MobDeath>,
    /// Datos sincronizados que cambiaron (hinchazón del creeper, cría que crece, fuego).
    pub data: Vec<ClientboundPacket>,
    /// Sonidos sueltos: `(id de entidad, nombre, fuente)`.
    pub sounds: Vec<(i32, &'static str, SoundSource)>,
    /// Eventos de entidad: corazones al enamorarse, humo al desaparecer.
    pub entity_events: Vec<(i32, i8)>,
    /// Objetos que suelta una criatura viva (el huevo de la gallina): `(x, y, z, objeto)`.
    pub laid: Vec<(f64, f64, f64, i32)>,
    /// Experiencia que sueltan las crías al nacer: `(x, y, z, puntos)`.
    pub experience: Vec<(f64, f64, f64, i32)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mob_uuids_are_distinct_per_entity() {
        assert_ne!(mob_uuid(1), mob_uuid(2));
    }

    #[test]
    fn each_spawn_egg_maps_back_to_its_kind() {
        for kind in MobKind::ALL {
            assert!(kind.spawn_egg() > 0, "{kind:?}");
            assert_eq!(MobKind::from_spawn_egg(kind.spawn_egg()), Some(kind));
            assert_eq!(MobKind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(MobKind::from_spawn_egg(1), None);
        assert_eq!(
            MobKind::from_name("minecraft:zombie"),
            Some(MobKind::Zombie)
        );
        assert_eq!(MobKind::from_name("ghast"), None);
        // Los huevos de 26.3 que ya se usaban.
        assert_eq!(MobKind::Chicken.spawn_egg(), 1280);
        assert_eq!(MobKind::Sheep.spawn_egg(), 1283);
    }

    #[test]
    fn the_kinds_have_their_registry_ids_and_vanilla_health() {
        let ids: Vec<i32> = MobKind::ALL.iter().map(|kind| kind.entity_type()).collect();
        assert_eq!(ids, vec![30, 101, 114, 26, 154, 118, 127, 32, 42]);
        assert_eq!(MobKind::Zombie.stats().max_health, 20.0);
        assert_eq!(MobKind::Enderman.stats().attack_damage, 7.0);
        assert_eq!(MobKind::Chicken.stats().max_health, 4.0);
        assert!(MobKind::Zombie.is_monster());
        assert!(!MobKind::Cow.is_monster());
        assert_eq!(MobKind::Creeper.loot_table(), "minecraft:entities/creeper");
    }

    #[test]
    fn animals_eat_their_breeding_food() {
        let wheat = mc_registry::domain::item_registry::item_id("wheat").unwrap();
        let carrot = mc_registry::domain::item_registry::item_id("carrot").unwrap();
        assert!(MobKind::Cow.eats(wheat));
        assert!(!MobKind::Cow.eats(carrot));
        assert!(MobKind::Pig.eats(carrot));
        assert!(!MobKind::Zombie.eats(wheat));
    }

    #[test]
    fn a_mob_box_is_reached_from_its_side() {
        let mob = Mob::new(1, MobKind::Zombie, 0.0, 64.0, 0.0);
        assert!(mob.within((1.0, 65.0, 0.0), 1.0));
        assert!(!mob.within((3.0, 65.0, 0.0), 1.0));
        let mut baby = Mob::new(2, MobKind::Cow, 0.0, 64.0, 0.0);
        baby.age = BABY_AGE;
        assert_eq!(baby.size(), (0.45, 0.7));
        assert!(data_packet(&baby).is_some());
        assert!(data_packet(&mob).is_none());
    }
}
