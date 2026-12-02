//! Efectos de los encantamientos de 26.3. Las fórmulas viven en este módulo.
//!
//! Filo, Protección e Irrompibilidad ya se aplican en el golpe y en el desgaste.
//! El resto entra por los mismos ganchos (daño, protección, minado, aire, arco,
//! experiencia y muerte). Lo que no tiene simulación (pesca, ballesta, tridente,
//! caminante gélido, canalización, ráfaga, estocada, paso de alma y las
//! velocidades de agua o sigilo) deja aquí el número del data pack y no cambia
//! el juego. Toque de seda, Fortuna y Saqueo viven en el botín. Maldición de
//! ligadura ya impide quitarse la armadura.

use super::damage::DamageKind;

/// Daño extra de Filo. El nivel 0 no suma.
/// `sharpness.json`: `add` lineal, base 1, +0,5 por nivel por encima del primero.
pub fn sharpness_bonus(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        1.0 + 0.5 * (level - 1) as f32
    }
}

/// `getDamageAfterMagicAbsorb` con el EPF ya sumado. El tope de 20 puntos es de
/// `CombatRules`, no del JSON.
pub fn after_protection(damage: f32, points: i32) -> f32 {
    let points = points.clamp(0, 20) as f32;
    damage * (1.0 - points / 25.0)
}

/// Probabilidad de que Irrompibilidad anule un punto de desgaste.
/// `unbreaking.json`: `remove_binomial`. Armadura `2·nivel / (5·(nivel+1))`;
/// el resto `nivel / (nivel+1)`.
pub fn unbreaking_ignore_chance(level: i32, armor: bool) -> f64 {
    if level <= 0 {
        return 0.0;
    }
    if armor {
        f64::from(2 * level) / f64::from(5 * (level + 1))
    } else {
        f64::from(level) / f64::from(level + 1)
    }
}

/// Puntos de desgaste que de verdad se aplican. `roll` devuelve un valor en `[0, 1)`.
/// Cada punto se anula si el tiro cae por debajo de la probabilidad.
pub fn apply_unbreaking(
    amount: i32,
    level: i32,
    armor: bool,
    mut roll: impl FnMut() -> f64,
) -> i32 {
    if amount <= 0 || level <= 0 {
        return amount.max(0);
    }
    let chance = unbreaking_ignore_chance(level, armor);
    let mut kept = 0;
    for _ in 0..amount {
        if roll() >= chance {
            kept += 1;
        }
    }
    kept
}

/// Castigo, Perdición de los artrópodos y Empalar: `add` lineal base 2,5.
/// Empalar mira el tipo (`#sensitive_to_impaling`), no si el objetivo está en el agua.
pub fn species_bonus(level: i32) -> f32 {
    linear(level, 2.5, 2.5)
}

/// Densidad (`density.json`): +0,5 por nivel y por bloque caído, solo en la maza.
pub fn density_bonus(level: i32, fallen_blocks: f32) -> f32 {
    if fallen_blocks <= 0.0 {
        0.0
    } else {
        linear(level, 0.5, 0.5) * fallen_blocks
    }
}

/// Quiebre (`breach.json`): `armor_effectiveness` −0,15 por nivel.
pub fn breach_amount(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        -0.15 * level as f32
    }
}

/// Defensa que queda tras Quiebre: `1 + cantidad`, entre 0 y 1.
pub fn armor_effectiveness(breach: f32) -> f32 {
    (1.0 + breach).clamp(0.0, 1.0)
}

/// Retroceso y Empuje (`knockback.json`, `punch.json`): el JSON suma 1 por nivel.
/// El golpe de carrera usa 0,5 de potencia, así que un nivel vale lo mismo.
pub fn knockback_power(level: i32) -> f64 {
    if level <= 0 {
        0.0
    } else {
        0.5 * f64::from(level)
    }
}

/// Aspecto ígneo (`fire_aspect.json`): segundos lineales base 4, +4 por nivel.
/// El nivel 1 son 4 s (80 tics) y el 2 son 8 s (160).
pub fn fire_aspect_ticks(level: i32) -> i32 {
    if level <= 0 {
        0
    } else {
        (linear(level, 4.0, 4.0) * 20.0) as i32
    }
}

/// Filo arrasador (`sweeping_edge.json`): `nivel / (nivel + 1)`.
pub fn sweeping_ratio(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        level as f32 / (level + 1) as f32
    }
}

/// Daño del barrido. Sin el encantamiento el ratio es 0 y queda en 1, como hasta ahora.
pub fn sweeping_damage(attack_damage: f32, ratio: f32) -> f32 {
    1.0 + ratio.max(0.0) * attack_damage.max(0.0)
}

/// Lentitud de Perdición (`bane_of_arthropods.json`): amplificador 3 y duración
/// lineal de 1,5 s, +0,5 por nivel. Las criaturas no tienen lista de efectos,
/// así que el golpe solo usa el daño.
pub fn bane_slowness_seconds(level: i32) -> f32 {
    linear(level, 1.5, 0.5)
}

/// Niveles sumados de la armadura puesta. Cada campo ya es la suma de las cuatro piezas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArmorEnchants {
    pub protection: i32,
    pub fire_protection: i32,
    pub blast_protection: i32,
    pub projectile_protection: i32,
    pub feather_falling: i32,
}

/// Puntos de `damage_protection` antes del tope de 20.
/// Protección genérica vale 1 por nivel en todo menos el vacío.
/// Protección contra el fuego, contra explosiones y contra proyectiles valen 2
/// en su tipo. Caída de pluma vale 3 en `#is_fall` (caída y perla).
pub fn protection_points(kind: DamageKind, armor: ArmorEnchants) -> i32 {
    if kind == DamageKind::OutOfWorld {
        return 0;
    }
    let mut points = armor.protection.max(0);
    if kind.is_fire() {
        points += armor.fire_protection.max(0) * 2;
    }
    if kind.is_explosion() {
        points += armor.blast_protection.max(0) * 2;
    }
    if kind.is_projectile() {
        points += armor.projectile_protection.max(0) * 2;
    }
    if matches!(kind, DamageKind::Fall | DamageKind::EnderPearl) {
        points += armor.feather_falling.max(0) * 3;
    }
    points
}

/// Protección contra el fuego (`fire_protection.json`): `burning_time`
/// `add_multiplied_base` −0,15 por nivel. La escala es `1 + suma`, nunca negativa.
pub fn burning_time_scale(fire_protection: i32) -> f32 {
    (1.0 - 0.15 * fire_protection.max(0) as f32).max(0.0)
}

/// Protección contra explosiones: `explosion_knockback_resistance` +0,15 por nivel.
pub fn blast_knockback_resistance(blast_protection: i32) -> f32 {
    (0.15 * blast_protection.max(0) as f32).clamp(0.0, 1.0)
}

/// Eficiencia (`efficiency.json`): `levels_squared` con +1. Solo se suma si la
/// herramienta ya mina ese bloque más rápido que la mano.
pub fn efficiency_bonus(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        (level * level) as f32 + 1.0
    }
}

/// Bajo el agua y sin tocar el suelo, vanilla multiplica la velocidad de minado
/// por 0,2. Afinidad acuática (`aqua_affinity.json`) suma 4 en
/// `submerged_mining_speed` (`add_multiplied_total`), y `0,2 · (1 + 4)` vuelve a 1.
pub fn mining_water_factor(underwater: bool, aqua_affinity: i32) -> f32 {
    if !underwater || aqua_affinity > 0 {
        1.0
    } else {
        0.2
    }
}

/// Respiración (`respiration.json`): el atributo `oxygen_bonus` es el nivel.
/// El juego no gasta aire cuando `nextInt(nivel + 1) > 0`, o sea si el tiro
/// en `[0, 1)` cae por debajo de `nivel / (nivel + 1)`.
pub fn respiration_keeps_air(level: i32, roll: f64) -> bool {
    level > 0 && roll < f64::from(level) / f64::from(level + 1)
}

/// Espinas (`thorns.json`): probabilidad `0,15 · nivel`.
pub fn thorns_chance(level: i32) -> f64 {
    if level <= 0 {
        0.0
    } else {
        0.15 * f64::from(level)
    }
}

/// Daño uniforme de 1 a 5. `roll` está en `[0, 1)`.
pub fn thorns_damage(roll: f64) -> f32 {
    let index = (roll.clamp(0.0, 0.999_999) * 5.0) as i32;
    (1 + index) as f32
}

/// Poder (`power.json`): el mismo `add` que Filo, sumado al daño de la flecha.
pub fn power_bonus(level: i32) -> f32 {
    sharpness_bonus(level)
}

/// Llama (`flame.json`): 100 tics (5 s) si el arco la tiene.
pub fn flame_ticks(level: i32) -> i32 {
    if level > 0 {
        100
    } else {
        0
    }
}

/// Infinidad (`infinity.json`): `ammo_use` a 0 solo con `minecraft:arrow`.
pub fn infinity_saves_arrow(level: i32) -> bool {
    level > 0
}

/// Reparación (`mending.json`): cada punto de experiencia repara 2 de durabilidad.
/// Si queda un punto suelto, gasta 1 de experiencia y repara 1.
/// Devuelve `(durabilidad reparada, experiencia gastada)`.
/// Vanilla elige una pieza al azar; aquí se elige la más dañada.
pub fn mending_repair(xp: i32, missing: i32) -> (i32, i32) {
    if xp <= 0 || missing <= 0 {
        return (0, 0);
    }
    let mut left_xp = xp;
    let mut left = missing;
    let mut repaired = 0;
    let mut spent = 0;
    while left_xp > 0 && left > 0 {
        if left >= 2 {
            left -= 2;
            repaired += 2;
        } else {
            left -= 1;
            repaired += 1;
        }
        left_xp -= 1;
        spent += 1;
    }
    (repaired, spent)
}

/// Maldición de desaparición: la pila no se suelta al morir.
pub fn vanishing_destroys(level: i32) -> bool {
    level > 0
}

/// Agilidad acuática. El movimiento lo manda el cliente: el número no cambia la velocidad.
pub fn depth_strider(level: i32) -> f32 {
    linear(level, 0.333_333_34, 0.333_333_34)
}

/// Sigilo rápido. Igual que Agilidad acuática: no hay comprobación de velocidad.
pub fn swift_sneak(level: i32) -> f32 {
    linear(level, 0.15, 0.15)
}

/// Paso de alma (`soul_speed.json`): +0,0405 de velocidad, +0,0105 por nivel.
/// No hay arena de almas que lo active.
pub fn soul_speed(level: i32) -> f32 {
    linear(level, 0.0405, 0.0105)
}

/// Caminante gélido (`frost_walker.json`): radio del disco, entre 0 y 16.
/// No se coloca hielo: no hay bloque de hielo escarchado en el minado.
pub fn frost_walker_radius(level: i32) -> i32 {
    if level <= 0 {
        0
    } else {
        (3 + (level - 1)).clamp(0, 16)
    }
}

/// Lealtad: aceleración de vuelta, +1 por nivel. El tridente no se lanza.
pub fn loyalty_acceleration(level: i32) -> f32 {
    linear(level, 1.0, 1.0)
}

/// Propulsión acuática (`riptide.json`): fuerza base 1,5, +0,75 por nivel.
pub fn riptide_strength(level: i32) -> f32 {
    linear(level, 1.5, 0.75)
}

/// Canalización: rayo al clavar en un bloque durante tormenta. No hay rayos.
pub fn channeling_would_strike(level: i32, thundering: bool, hit_block: bool) -> bool {
    level > 0 && thundering && hit_block
}

/// Atracción: −5 s de espera por nivel. No hay pesca.
pub fn lure_seconds(level: i32) -> f32 {
    linear(level, 5.0, 5.0)
}

/// Suerte del mar: +1 de suerte por nivel. No hay pesca.
pub fn luck_of_the_sea(level: i32) -> i32 {
    level.max(0)
}

/// Multidisparo: +2 proyectiles y +10° de abertura por nivel. La ballesta no dispara.
pub fn multishot_extra(level: i32) -> i32 {
    if level <= 0 {
        0
    } else {
        2 * level
    }
}

pub fn multishot_spread(level: i32) -> f32 {
    linear(level, 10.0, 10.0)
}

/// Perforación: +1 de atravesar por nivel.
pub fn piercing(level: i32) -> i32 {
    level.max(0)
}

/// Carga rápida: −0,25 s de carga por nivel.
pub fn quick_charge_seconds(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        -0.25 * level as f32
    }
}

/// Ráfaga (`wind_burst.json`): los tres primeros niveles usan la tabla
/// 1,2 / 1,75 / 2,2; el resto, el lineal de reserva (base 1,5, +0,35).
/// No hay golpe de maza en el aire que la dispare.
pub fn wind_burst_knockback(level: i32) -> f32 {
    match level {
        i32::MIN..=0 => 0.0,
        1 => 1.2,
        2 => 1.75,
        3 => 2.2,
        _ => linear(level, 1.5, 0.35),
    }
}

/// Estocada (`lunge.json`): impulso 0,458 por nivel y agotamiento 4 por nivel.
/// No hay ataque de lanza.
pub fn lunge_impulse(level: i32) -> f32 {
    linear(level, 0.458, 0.458)
}

pub fn lunge_exhaustion(level: i32) -> f32 {
    linear(level, 4.0, 4.0)
}

fn linear(level: i32, base: f32, per_level: f32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        base + per_level * (level - 1) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filo_protege_y_la_irrompibilidad_sigue_el_data_pack() {
        assert_eq!(sharpness_bonus(0), 0.0);
        assert_eq!(sharpness_bonus(1), 1.0);
        assert_eq!(sharpness_bonus(5), 3.0);
        assert_eq!(after_protection(25.0, 5), 20.0);
        assert!(
            (after_protection(25.0, 100) - 5.0).abs() < 1.0e-4,
            "el tope son 20 puntos"
        );
        assert_eq!(unbreaking_ignore_chance(3, false), 0.75);
        assert_eq!(unbreaking_ignore_chance(1, true), 2.0 / 10.0);
        assert_eq!(
            apply_unbreaking(4, 1, false, || 0.0),
            0,
            "un tiro bajo anula el punto"
        );
        assert_eq!(apply_unbreaking(4, 1, false, || 0.9), 4);
    }

    #[test]
    fn el_golpe_suma_castigo_densidad_quiebre_fuego_y_barrido() {
        assert_eq!(species_bonus(0), 0.0);
        assert_eq!(species_bonus(4), 10.0);
        assert_eq!(density_bonus(2, 0.0), 0.0);
        assert_eq!(density_bonus(2, 4.0), 4.0);
        assert_eq!(breach_amount(4), -0.6);
        assert!((armor_effectiveness(-0.6) - 0.4).abs() < 1.0e-5);
        assert_eq!(armor_effectiveness(-2.0), 0.0);
        assert_eq!(knockback_power(2), 1.0);
        assert_eq!(fire_aspect_ticks(1), 80);
        assert_eq!(fire_aspect_ticks(2), 160);
        assert_eq!(sweeping_ratio(0), 0.0);
        assert_eq!(sweeping_ratio(1), 0.5);
        assert_eq!(sweeping_damage(6.0, 0.0), 1.0);
        assert_eq!(sweeping_damage(6.0, 0.5), 4.0);
        assert_eq!(bane_slowness_seconds(1), 1.5);
        assert_eq!(bane_slowness_seconds(3), 2.5);
    }

    #[test]
    fn la_proteccion_depende_del_tipo_y_el_fuego_dura_menos() {
        let armor = ArmorEnchants {
            protection: 4,
            fire_protection: 2,
            blast_protection: 1,
            projectile_protection: 3,
            feather_falling: 4,
        };
        assert_eq!(protection_points(DamageKind::PlayerAttack, armor), 4);
        assert_eq!(protection_points(DamageKind::Lava, armor), 4 + 4);
        assert_eq!(protection_points(DamageKind::Explosion, armor), 4 + 2);
        assert_eq!(protection_points(DamageKind::Arrow, armor), 4 + 6);
        assert_eq!(protection_points(DamageKind::Fall, armor), 4 + 12);
        assert_eq!(protection_points(DamageKind::EnderPearl, armor), 4 + 12);
        assert_eq!(protection_points(DamageKind::OutOfWorld, armor), 0);
        assert!((burning_time_scale(1) - 0.85).abs() < 1.0e-5);
        assert_eq!(burning_time_scale(10), 0.0);
        assert!((blast_knockback_resistance(1) - 0.15).abs() < 1.0e-5);
        assert_eq!(blast_knockback_resistance(20), 1.0);
    }

    #[test]
    fn minar_bajo_el_agua_y_respirar_siguen_el_data_pack() {
        assert_eq!(efficiency_bonus(0), 0.0);
        assert_eq!(efficiency_bonus(5), 26.0);
        assert_eq!(mining_water_factor(false, 0), 1.0);
        assert_eq!(mining_water_factor(true, 0), 0.2);
        assert_eq!(mining_water_factor(true, 1), 1.0);
        assert!(!respiration_keeps_air(0, 0.0));
        assert!(respiration_keeps_air(3, 0.7));
        assert!(!respiration_keeps_air(3, 0.8));
    }

    #[test]
    fn arco_espinas_y_reparacion() {
        assert_eq!(power_bonus(5), 3.0);
        assert_eq!(flame_ticks(1), 100);
        assert_eq!(flame_ticks(0), 0);
        assert!(infinity_saves_arrow(1));
        assert!(!infinity_saves_arrow(0));
        assert!((thorns_chance(3) - 0.45).abs() < 1.0e-9);
        assert_eq!(thorns_damage(0.0), 1.0);
        assert_eq!(thorns_damage(0.99), 5.0);
        assert_eq!(mending_repair(2, 5), (4, 2));
        assert_eq!(mending_repair(1, 1), (1, 1));
        assert_eq!(mending_repair(3, 0), (0, 0));
        assert!(vanishing_destroys(1));
    }

    #[test]
    fn lo_que_aun_no_se_simula_tiene_el_numero_del_data_pack() {
        assert!((depth_strider(3) - 1.0).abs() < 1.0e-5);
        assert!((swift_sneak(2) - 0.3).abs() < 1.0e-5);
        assert!((soul_speed(1) - 0.0405).abs() < 1.0e-6);
        assert_eq!(frost_walker_radius(1), 3);
        assert_eq!(frost_walker_radius(20), 16);
        assert_eq!(loyalty_acceleration(3), 3.0);
        assert!((riptide_strength(2) - 2.25).abs() < 1.0e-5);
        assert!(!channeling_would_strike(1, false, true));
        assert!(channeling_would_strike(1, true, true));
        assert_eq!(lure_seconds(3), 15.0);
        assert_eq!(luck_of_the_sea(3), 3);
        assert_eq!(multishot_extra(1), 2);
        assert_eq!(multishot_spread(1), 10.0);
        assert_eq!(piercing(4), 4);
        assert_eq!(quick_charge_seconds(3), -0.75);
        assert_eq!(wind_burst_knockback(1), 1.2);
        assert_eq!(wind_burst_knockback(3), 2.2);
        assert!((wind_burst_knockback(4) - 2.55).abs() < 1.0e-5);
        assert!((lunge_impulse(2) - 0.916).abs() < 1.0e-5);
        assert_eq!(lunge_exhaustion(2), 8.0);
    }
}
