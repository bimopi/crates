use crate::domain::combat::damage::DamageKind;
use crate::domain::combat::durability;
use crate::domain::combat::packets::{self as combat_packets, CombatAction, CombatPacket, DataValue, SoundSource};
use crate::domain::combat::rules::{self as combat_rules, Attacker, HurtCooldown, HurtVerdict};
use crate::domain::combat::shield;
use crate::domain::combat::enchantments::{self, ArmorEnchants};
use crate::domain::combat::weapons::{self, WeaponClass, WeaponStats};
use crate::domain::effects::{self, ActiveEffects, Effect, EffectInstance};
use crate::domain::experience::{self as xp, Experience};
use crate::domain::food_effects;
use crate::domain::mobs::ai as mob_ai;
use crate::domain::projectiles::{self, Projectile, ProjectileKind, Shooter};
use crate::domain::mobs::Mob;
use crate::domain::world_state::{MobHit, MobHurt};
use crate::ports::PlayerDamage;
// Combate del jugador: golpes a criaturas y a otros jugadores, daño recibido con escudo,
// armadura, efectos y empuje, experiencia, pociones, arco y objetos arrojadizos.
// Es otro `impl Session` del mismo módulo (ver `mod.rs`).

use crate::domain::combat::armor;

/// Alcance máximo para pegar: 3 bloques de vanilla y 3 de tolerancia (`isWithinAttackRange`).
const ATTACK_REACH: f64 = 6.0;
/// Índices de datos sincronizados del jugador: banderas de uso y absorción.
const DATA_LIVING_FLAGS: u8 = 8;
const DATA_PLAYER_ABSORPTION: u8 = 17;

/// Lo que el jugador tiene en uso con el clic derecho mantenido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UseKind {
    Bow,
    Drink,
    Shield,
}

#[derive(Debug, Clone, Copy)]
struct ItemUse {
    kind: UseKind,
    menu_slot: usize,
    hand: i32,
    item_id: i32,
    started: Instant,
}

/// Estado de combate de un jugador.
struct CombatState {
    /// Último reinicio de la barra de ataque (golpe, balanceo o cambio de objeto).
    attack_reset: Instant,
    sprinting: bool,
    effects: ActiveEffects,
    effect_clock: Instant,
    absorption: f32,
    hurt: HurtCooldown,
    hurt_clock: Instant,
    using: Option<ItemUse>,
    /// El escudo no sirve hasta entonces (lo desactivó un hacha).
    shield_ready_at: Option<Instant>,
    /// Enfriamiento de la perla de ender (`EnderpearlItem`: 20 tics).
    pearl_ready_at: Option<Instant>,
    last_feet: Option<(f64, f64, f64)>,
    horizontal_speed_sq: f64,
    orb_clock: Instant,
    /// Lo último que se dijo al registro: ¿se le puede atacar?
    vulnerable: Option<bool>,
    /// Estado del dado de Irrompibilidad. Cero todavía no se ha sembrado.
    durability_rng: u64,
    /// Planeando con élitros (`Entity.isFallFlying`).
    fall_flying: bool,
    glide_velocity: (f64, f64, f64),
    glide_ticks: u32,
}

impl CombatState {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            attack_reset: now,
            sprinting: false,
            effects: ActiveEffects::default(),
            effect_clock: now,
            absorption: 0.0,
            hurt: HurtCooldown::default(),
            hurt_clock: now,
            using: None,
            shield_ready_at: None,
            pearl_ready_at: None,
            last_feet: None,
            horizontal_speed_sq: 0.0,
            orb_clock: now,
            vulnerable: None,
            durability_rng: 0,
            fall_flying: false,
            glide_velocity: (0.0, 0.0, 0.0),
            glide_ticks: 0,
        }
    }
}

fn item_name(item_id: i32) -> &'static str {
    mc_registry::domain::item_registry::item_name(item_id).unwrap_or("")
}

fn item_id_of(name: &str) -> i32 {
    mc_registry::domain::item_registry::item_id(name).unwrap_or(-1)
}

/// Paquete de un orbe de experiencia: su valor va en el campo de datos.
fn orb_packet(orb: &crate::domain::experience::ExperienceOrb) -> ClientboundPacket {
    ClientboundPacket::Combat(CombatPacket::Spawn {
        entity_id: orb.entity_id,
        uuid: Uuid::from_u128(0xE000_0000_0000_0000 | u128::from(orb.entity_id as u32)),
        entity_type: xp::ORB_ENTITY_TYPE,
        position: (orb.x, orb.y, orb.z),
        velocity: (orb.vx, orb.vy, orb.vz),
        yaw: 0.0,
        pitch: 0.0,
        data: orb.value,
    })
}

include!("combat/handle_combat_to_receive_damage.rs");
include!("combat/knock_back_to_broadcast_living_flags.rs");
include!("combat/stop_using_to_after_block_placed.rs");
