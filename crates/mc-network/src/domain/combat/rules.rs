//! Fórmulas de un golpe: barra de ataque, críticos, barrido, armadura, resistencia,
//! absorción, invulnerabilidad tras un golpe y retroceso.

use super::armor::ArmorTotals;
use super::weapons::WeaponStats;

/// Empuje de un golpe normal (`dealDefaultKnockback`).
pub const BASE_KNOCKBACK: f64 = 0.4;
/// Extra de un golpe corriendo con la barra llena (`Player.attack`).
pub const SPRINT_KNOCKBACK: f32 = 0.5;
/// Tics de invulnerabilidad tras un golpe completo (`damageCooldownTime`).
pub const HURT_COOLDOWN_TICKS: i32 = 20;
/// Mitad de la invulnerabilidad: hasta aquí un golpe más fuerte solo cuenta la diferencia.
pub const HURT_HALF_COOLDOWN: i32 = 10;

/// `Player.getAttackStrengthScale(0.5)`: cuánto de cargada está la barra de ataque.
pub fn attack_strength(ticks_since_reset: f32, weapon: &WeaponStats) -> f32 {
    ((ticks_since_reset + 0.5) / weapon.cooldown_ticks()).clamp(0.0, 1.0)
}

/// Lo que sabe el atacante de sí mismo cuando golpea.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attacker {
    pub weapon: WeaponStats,
    /// Daño extra de efectos (Fuerza suma 3 por nivel, Debilidad resta 4).
    pub effect_bonus: f32,
    /// Filo, y el daño extra de Castigo, Perdición, Empalar o Densidad.
    /// Va en el daño base antes de la barra.
    pub enchant_bonus: f32,
    pub strength: f32,
    pub sprinting: bool,
    pub on_ground: bool,
    pub falling: bool,
    pub in_water: bool,
    /// Velocidad horizontal al cuadrado del último tic, para el barrido.
    pub horizontal_speed_sq: f64,
}

/// Resultado de `Player.attack` antes de que la víctima lo reciba.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackOutcome {
    pub damage: f32,
    pub critical: bool,
    pub sweep: bool,
    /// Golpe con la barra llena (sonido fuerte o débil).
    pub full_strength: bool,
    /// Empuje extra sobre el normal: 0,5 si se corría con la barra llena.
    pub knockback_bonus: f32,
}

/// Velocidad de andar del jugador por tic, para el límite del barrido (`getSpeed() * 2.5`).
const PLAYER_SPEED: f64 = 0.1;

/// `Player.attack`: escala el daño por la barra (Filo ya va en `enchant_bonus`), decide crítico,
/// golpe de carrera y barrido. `None` si no hace daño.
pub fn player_attack(attacker: &Attacker) -> Option<AttackOutcome> {
    let strength = attacker.strength;
    let base =
        (attacker.weapon.attack_damage + attacker.effect_bonus + attacker.enchant_bonus).max(0.0);
    let mut damage = base * (0.2 + strength * strength * 0.8);
    if damage <= 0.0 {
        return None;
    }
    let full_strength = strength > 0.9;
    let knockback_attack = attacker.sprinting && full_strength;
    // `canCriticalAttack`: cayendo, sin tocar el suelo ni el agua, y sin correr.
    let critical = full_strength
        && attacker.falling
        && !attacker.on_ground
        && !attacker.in_water
        && !attacker.sprinting;
    if critical {
        damage *= 1.5;
    }
    let sweep = full_strength
        && !critical
        && !knockback_attack
        && attacker.on_ground
        && attacker.horizontal_speed_sq < (PLAYER_SPEED * 2.5).powi(2)
        && attacker.weapon.is_sword();
    Some(AttackOutcome {
        damage,
        critical,
        sweep,
        full_strength,
        knockback_bonus: if knockback_attack {
            SPRINT_KNOCKBACK
        } else {
            0.0
        },
    })
}

/// Daño del barrido (`doSweepAttack`). Sin Filo arrasador el ratio es 0 y queda en 1.
pub fn sweep_damage(attack_damage: f32, ratio: f32) -> f32 {
    super::enchantments::sweeping_damage(attack_damage, ratio)
}

/// `CombatRules.getDamageAfterAbsorb`.
pub fn after_armor(damage: f32, armor: &ArmorTotals) -> f32 {
    let toughness = 2.0 + armor.toughness / 4.0;
    let real = (armor.defense - damage / toughness).clamp(armor.defense * 0.2, 20.0);
    damage * (1.0 - real / 25.0)
}

/// Resistencia (`getDamageAfterMagicAbsorb`): 20 % menos por nivel.
pub fn after_resistance(damage: f32, resistance_amplifier: Option<i32>) -> f32 {
    match resistance_amplifier {
        Some(amplifier) => {
            let absorb = 25 - (amplifier + 1) * 5;
            (damage * absorb as f32 / 25.0).max(0.0)
        }
        None => damage,
    }
}

/// Reparte el daño entre los corazones de absorción y la vida. Devuelve
/// `(daño a la vida, absorción que queda)`.
pub fn soak_absorption(damage: f32, absorption: f32) -> (f32, f32) {
    let left = (damage - absorption).max(0.0);
    (left, (absorption - (damage - left)).max(0.0))
}

/// Invulnerabilidad tras un golpe (`damageCooldownTime` y `lastHurt`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HurtCooldown {
    pub ticks: i32,
    pub last_damage: f32,
}

/// Qué parte de un golpe cuenta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HurtVerdict {
    /// Golpe completo: daño entero, animación, empuje y sonido.
    Full(f32),
    /// Llega en la segunda mitad del enfriamiento y pega más: solo cuenta la diferencia.
    Partial(f32),
    /// Llega durante el enfriamiento y no pega más que el anterior.
    Ignored,
}

impl HurtCooldown {
    pub fn tick(&mut self, ticks: i32) {
        self.ticks = (self.ticks - ticks).max(0);
    }

    pub fn judge(&mut self, damage: f32) -> HurtVerdict {
        if self.ticks > HURT_HALF_COOLDOWN {
            if damage <= self.last_damage {
                return HurtVerdict::Ignored;
            }
            let extra = damage - self.last_damage;
            self.last_damage = damage;
            HurtVerdict::Partial(extra)
        } else {
            self.last_damage = damage;
            self.ticks = HURT_COOLDOWN_TICKS;
            HurtVerdict::Full(damage)
        }
    }
}

/// `LivingEntity.knockback`: nueva velocidad tras un empuje de `power` desde la
/// dirección `(xd, zd)` (del golpeado hacia el que pega, como en vanilla).
pub fn knockback(
    velocity: (f64, f64, f64),
    on_ground: bool,
    power: f64,
    xd: f64,
    zd: f64,
    resistance: f64,
) -> (f64, f64, f64) {
    let power = power * (1.0 - resistance.clamp(0.0, 1.0));
    if power <= 0.0 {
        return velocity;
    }
    let (mut xd, mut zd) = (xd, zd);
    if xd * xd + zd * zd < 1.0e-5 {
        // Vanilla elige una dirección al azar; aquí una fija y diminuta.
        xd = 0.005;
        zd = 0.0;
    }
    let length = xd.hypot(zd);
    let (push_x, push_z) = (xd / length * power, zd / length * power);
    (
        velocity.0 / 2.0 - push_x,
        if on_ground {
            (velocity.1 / 2.0 + power).min(0.4)
        } else {
            velocity.1
        },
        velocity.2 / 2.0 - push_z,
    )
}

/// Dirección del empuje de un golpe dado mirando a `yaw` (`causeExtraKnockback`):
/// `(sin(yaw), -cos(yaw))`, que `knockback` resta.
pub fn facing_push(yaw: f32) -> (f64, f64) {
    let radians = f64::from(yaw).to_radians();
    (radians.sin(), -radians.cos())
}

#[cfg(test)]
mod tests {
    use super::super::item;
    use super::super::weapons::weapon_stats;
    use super::*;

    fn attacker(strength: f32) -> Attacker {
        Attacker {
            weapon: weapon_stats(item("diamond_sword")),
            effect_bonus: 0.0,
            enchant_bonus: 0.0,
            strength,
            sprinting: false,
            on_ground: true,
            falling: false,
            in_water: false,
            horizontal_speed_sq: 0.0,
        }
    }

    #[test]
    fn the_attack_bar_scales_damage() {
        let full = player_attack(&attacker(1.0)).unwrap();
        assert_eq!(full.damage, 7.0);
        assert!(full.full_strength);
        assert!(full.sweep, "espada en el suelo sin correr barre");
        let spam = player_attack(&attacker(0.0)).unwrap();
        assert!((spam.damage - 1.4).abs() < 1e-5);
        assert!(!spam.sweep);
        let weapon = weapon_stats(item("diamond_sword"));
        assert!((attack_strength(12.0, &weapon) - 1.0).abs() < 1e-6);
        assert!((attack_strength(5.75, &weapon) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn falling_full_hits_are_critical_and_sprinting_ones_push() {
        let mut falling = attacker(1.0);
        falling.on_ground = false;
        falling.falling = true;
        let crit = player_attack(&falling).unwrap();
        assert!(crit.critical);
        assert_eq!(crit.damage, 10.5);
        falling.sprinting = true;
        let sprint = player_attack(&falling).unwrap();
        assert!(!sprint.critical);
        assert_eq!(sprint.knockback_bonus, 0.5);
    }

    #[test]
    fn armor_follows_combat_rules() {
        let none = ArmorTotals::default();
        assert_eq!(after_armor(10.0, &none), 10.0);
        let diamond = ArmorTotals {
            defense: 20.0,
            toughness: 8.0,
            knockback_resistance: 0.0,
        };
        // 20 - 10/4 = 17.5 puntos efectivos: queda un 30 %.
        assert!((after_armor(10.0, &diamond) - 3.0).abs() < 1e-5);
        let iron = ArmorTotals {
            defense: 15.0,
            toughness: 0.0,
            knockback_resistance: 0.0,
        };
        // Golpe enorme: la armadura nunca baja del 20 % de sus puntos.
        assert!((after_armor(100.0, &iron) - 88.0).abs() < 1e-4);
    }

    #[test]
    fn resistance_and_absorption_soak_damage() {
        assert_eq!(after_resistance(10.0, None), 10.0);
        assert_eq!(after_resistance(10.0, Some(0)), 8.0);
        assert_eq!(after_resistance(10.0, Some(4)), 0.0);
        assert_eq!(soak_absorption(3.0, 4.0), (0.0, 1.0));
        assert_eq!(soak_absorption(6.0, 4.0), (2.0, 0.0));
    }

    #[test]
    fn a_second_hit_in_the_cooldown_only_counts_the_difference() {
        let mut cooldown = HurtCooldown::default();
        assert_eq!(cooldown.judge(4.0), HurtVerdict::Full(4.0));
        cooldown.tick(5);
        assert_eq!(cooldown.judge(3.0), HurtVerdict::Ignored);
        assert_eq!(cooldown.judge(6.0), HurtVerdict::Partial(2.0));
        cooldown.tick(10);
        assert_eq!(cooldown.judge(1.0), HurtVerdict::Full(1.0));
    }

    #[test]
    fn knockback_pushes_away_and_lifts_from_the_ground() {
        // El que pega está al norte (-z): la víctima sale hacia +z.
        let velocity = knockback((0.0, 0.0, 0.0), true, 0.4, 0.0, -1.0, 0.0);
        assert!((velocity.2 - 0.4).abs() < 1e-9);
        assert!((velocity.1 - 0.4).abs() < 1e-9);
        let resisted = knockback((0.0, 0.0, 0.0), true, 0.4, 0.0, -1.0, 1.0);
        assert_eq!(resisted, (0.0, 0.0, 0.0));
        let (x, z) = facing_push(0.0);
        assert!(x.abs() < 1e-9 && (z + 1.0).abs() < 1e-9);
    }
}
