//! Filo, Protección e Irrompibilidad con los efectos del data pack de 26.3.
//!
//! `enchantment/sharpness.json`: `minecraft:add` lineal, base 1, +0,5 por nivel
//! por encima del primero. Se suma al daño de ataque antes de la barra.
//! `enchantment/protection.json`: un punto de `damage_protection` por nivel. El
//! total se capa a 20 y el daño queda multiplicado por `1 - puntos/25`
//! (`CombatRules.getDamageAfterMagicAbsorb`).
//! `enchantment/unbreaking.json`: `remove_binomial`. En armadura la probabilidad
//! de quitar cada punto es `2·nivel / (5·(nivel+1))`. En el resto,
//! `nivel / (nivel+1)`.

/// Daño extra de Filo. El nivel 0 no suma.
pub fn sharpness_bonus(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        1.0 + 0.5 * (level - 1) as f32
    }
}

/// `getDamageAfterMagicAbsorb` con el EPF ya sumado.
pub fn after_protection(damage: f32, points: i32) -> f32 {
    let points = points.clamp(0, 20) as f32;
    damage * (1.0 - points / 25.0)
}

/// Probabilidad de que Irrompibilidad anule un punto de desgaste.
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
pub fn apply_unbreaking(amount: i32, level: i32, armor: bool, mut roll: impl FnMut() -> f64) -> i32 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filo_protege_y_la_irrompibilidad_sigue_el_data_pack() {
        assert_eq!(sharpness_bonus(0), 0.0);
        assert_eq!(sharpness_bonus(1), 1.0);
        assert_eq!(sharpness_bonus(5), 3.0);
        assert_eq!(after_protection(25.0, 5), 20.0);
        assert!((after_protection(25.0, 100) - 5.0).abs() < 1.0e-4, "el tope son 20 puntos");
        assert_eq!(unbreaking_ignore_chance(3, false), 0.75);
        assert_eq!(unbreaking_ignore_chance(1, true), 2.0 / 10.0);
        assert_eq!(apply_unbreaking(4, 1, false, || 0.0), 0, "un tiro bajo anula el punto");
        assert_eq!(apply_unbreaking(4, 1, false, || 0.9), 4);
    }
}
