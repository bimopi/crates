//! Paquetes del combate, las criaturas, la experiencia y los efectos. Van en dos
//! variantes propias de `ServerboundPacket` y `ClientboundPacket` para no tocar el
//! resto del protocolo; el códec está en `application/codec/packet/combat.rs`.

use crate::domain::{BlockCoord, Uuid};

/// Lo que manda el cliente al pegar, interactuar o cambiar de postura.
#[derive(Debug, Clone, PartialEq)]
pub enum CombatAction {
    /// `ServerboundAttackPacket` (0x01): golpe a una entidad.
    Attack { entity_id: i32 },
    /// `ServerboundInteractPacket` (0x1a): clic derecho sobre una entidad.
    Interact {
        entity_id: i32,
        hand: i32,
        location: (f64, f64, f64),
        sneaking: bool,
    },
    /// `ServerboundPunchPacket` (0x2e): el brazo se balancea (clic izquierdo al aire).
    Punch,
    /// `ServerboundPlayerCommandPacket` (0x2a): correr, dejar de correr...
    PlayerCommand { action: i32, data: i32 },
}

/// Órdenes de `ServerboundPlayerCommandPacket.Action`.
pub const COMMAND_START_SPRINTING: i32 = 1;
pub const COMMAND_STOP_SPRINTING: i32 = 2;
pub const COMMAND_START_FALL_FLYING: i32 = 6;
/// Bandera compartida `DATA_SHARED_FLAGS_ID` (índice 0): planeando con élitros.
pub const FLAG_FALL_FLYING: u8 = 0x80;

/// Valor de un dato sincronizado de entidad (`EntityDataSerializers`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DataValue {
    Byte(u8),
    Int(i32),
    Float(f32),
    Bool(bool),
    /// `ParticleTypes.DRAGON_BREATH` con potencia 1 (`PowerParticleOption`).
    /// El id de serializador es 16 y el de la partícula es 15 en 26.3.
    DragonBreath,
    /// `EntityDataSerializers.OPTIONAL_BLOCK_POS` (id 11 en 26.3): rayo de `EndCrystal`.
    OptPos(Option<BlockCoord>),
    /// `EntityDataSerializers.DIRECTION` (id 12 en 26.3): cara de anclaje del Shulker.
    Direction(i32),
    /// `EntityDataSerializers.ITEM_STACK` (id 7 en 26.3): objeto en un marco (`ItemFrame`).
    Item(crate::domain::ItemStack),
    /// `EntityDataSerializers.OPTIONAL_UNSIGNED_INT` (id 19 en 26.3): 0 si `None`, `id + 1` si `Some`.
    OptionalUnsignedInt(Option<i32>),
}

/// Fuente de un sonido (`SoundSource`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundSource {
    Blocks = 4,
    Hostile = 5,
    Neutral = 6,
    Players = 7,
}

/// Lo que el servidor manda sobre golpes, criaturas, experiencia y efectos.
#[derive(Debug, Clone, PartialEq)]
pub enum CombatPacket {
    /// `ClientboundAnimatePacket` (0x02): 1 crítico, 2 crítico mágico.
    Animate { entity_id: i32, action: u8 },
    /// `ClientboundSwingAnimationPacket` (0x7b): balanceo del brazo.
    Swing {
        entity_id: i32,
        hand: i32,
        /// `SwingAnimationType`: 1 golpe (`whack`), 2 estocada.
        kind: i32,
        duration: i32,
    },
    /// `ClientboundHurtAnimationPacket` (0x2b): parpadeo rojo y sacudida desde `yaw`.
    HurtAnimation { entity_id: i32, yaw: f32 },
    /// `ClientboundDamageEventPacket` (0x19).
    DamageEvent {
        entity_id: i32,
        /// Índice en el registro sincronizado `minecraft:damage_type`.
        damage_type: i32,
        cause_id: Option<i32>,
        direct_id: Option<i32>,
        position: Option<(f64, f64, f64)>,
    },
    /// `ClientboundEntityEventPacket` (0x22): 3 muerte, 2 herida, 18 amor...
    EntityEvent { entity_id: i32, event: i8 },
    /// `ClientboundSetEntityMotionPacket` (0x67): velocidad en bloques por tic.
    Motion {
        entity_id: i32,
        velocity: (f64, f64, f64),
    },
    /// `ClientboundAddEntityPacket` (0x01) con velocidad y giro, para proyectiles.
    Spawn {
        entity_id: i32,
        uuid: Uuid,
        entity_type: i32,
        position: (f64, f64, f64),
        velocity: (f64, f64, f64),
        yaw: f32,
        pitch: f32,
        data: i32,
    },
    /// `ClientboundSetEntityDataPacket` (0x65) con valores sueltos.
    EntityData {
        entity_id: i32,
        values: Vec<(u8, DataValue)>,
    },
    /// `ClientboundSetExperiencePacket` (0x69).
    Experience {
        progress: f32,
        level: i32,
        total: i32,
    },
    /// `ClientboundUpdateMobEffectPacket` (0x87).
    UpdateEffect {
        entity_id: i32,
        effect: i32,
        amplifier: i32,
        duration: i32,
        flags: u8,
    },
    /// `ClientboundRemoveMobEffectPacket` (0x4f).
    RemoveEffect { entity_id: i32, effect: i32 },
    /// `ClientboundPlayerCombatKillPacket` (0x45): pantalla de muerte con su mensaje.
    CombatKill { player_id: i32, message: String },
    /// `ClientboundSoundPacket` (0x77) con el sonido por nombre (holder directo).
    Sound {
        name: &'static str,
        source: SoundSource,
        position: (f64, f64, f64),
        volume: f32,
        pitch: f32,
        seed: i64,
    },
    /// `ClientboundSoundEntityPacket` (0x76): un sonido que sigue a la entidad.
    EntitySound {
        name: &'static str,
        source: SoundSource,
        entity_id: i32,
        volume: f32,
        pitch: f32,
        seed: i64,
    },
    /// `ClientboundLevelParticlesPacket` (0x30) de partículas sin opciones.
    Particles {
        particle: i32,
        position: (f64, f64, f64),
        spread: (f32, f32, f32),
        speed: f32,
        count: i32,
    },
    /// `ClientboundLevelEventPacket` (0x2f): 2001 rotura de bloque (sonido y trozos).
    LevelEvent {
        event: i32,
        position: BlockCoord,
        data: i32,
    },
    /// `ClientboundLevelEventPacket` global (`globalEvent = true`): 1028 muerte del dragón.
    GlobalLevelEvent {
        event: i32,
        position: BlockCoord,
        data: i32,
    },
    /// `ClientboundCooldownPacket` (0x16): enfriamiento de un objeto (el escudo).
    Cooldown { group: &'static str, ticks: i32 },
    /// `ClientboundExplodePacket` (0x24) sin trozos de bloque ni empuje propio.
    Explode {
        center: (f64, f64, f64),
        radius: f32,
        block_count: i32,
    },
}

/// Eventos de entidad de `EntityEvent` que se usan.
pub const EVENT_DEATH: i8 = 3;
pub const EVENT_POOF: i8 = 60;
pub const EVENT_LOVE_HEARTS: i8 = 18;
pub const EVENT_PROJECTILE_HIT: i8 = 3;
pub const EVENT_MAINHAND_BREAK: i8 = 47;
pub const EVENT_OFFHAND_BREAK: i8 = 48;
pub const EVENT_HEAD_BREAK: i8 = 49;
pub const EVENT_CHEST_BREAK: i8 = 50;
pub const EVENT_LEGS_BREAK: i8 = 51;
pub const EVENT_FEET_BREAK: i8 = 52;
pub const EVENT_TELEPORT: i8 = 46;
pub const EVENT_FIREWORK_EXPLODE: i8 = 17;

/// Partículas de `ParticleTypes` (orden de registro de 26.3).
pub const PARTICLE_CRIT: i32 = 13;
pub const PARTICLE_DAMAGE_INDICATOR: i32 = 14;
pub const PARTICLE_ENCHANTED_HIT: i32 = 25;
pub const PARTICLE_EXPLOSION_EMITTER: i32 = 29;
pub const PARTICLE_EXPLOSION: i32 = 30;
pub const PARTICLE_HEART: i32 = 55;
pub const PARTICLE_POOF: i32 = 69;
pub const PARTICLE_PORTAL: i32 = 70;
pub const PARTICLE_SWEEP_ATTACK: i32 = 77;

/// Evento de nivel de rotura de bloque: el cliente pone el sonido y los trozos.
pub const LEVEL_EVENT_BLOCK_BREAK: i32 = 2001;
/// Teletransporte del huevo de dragón (`PARTICLES_DRAGON_EGG_TELEPORT`).
pub const LEVEL_EVENT_DRAGON_EGG_TELEPORT: i32 = 2015;
