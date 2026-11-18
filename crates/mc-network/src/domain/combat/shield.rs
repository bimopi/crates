//! El escudo (`BlocksAttacks` del escudo de 26.3 y `LivingEntity.applyItemBlocking`).

/// Tics alzado antes de empezar a parar (`block_delay_seconds` 0.25).
pub const BLOCK_DELAY_TICKS: u32 = 5;
/// Ángulo horizontal que cubre a cada lado de la mirada, en grados.
pub const BLOCKING_ANGLE_DEGREES: f64 = 90.0;

/// Daño parado por un escudo alzado. `look_yaw` es la mirada del que se cubre en
/// grados de Minecraft; `victim` y `source` son posiciones (solo cuenta el plano).
/// Sin posición de origen (p. ej. una caída) vanilla usa un ángulo de 180°: no para.
pub fn blocked_damage(
    damage: f32,
    look_yaw: f32,
    victim: (f64, f64, f64),
    source: Option<(f64, f64, f64)>,
) -> f32 {
    let Some(source) = source else {
        return 0.0;
    };
    let (dx, dz) = (source.0 - victim.0, source.2 - victim.2);
    let length = dx.hypot(dz);
    if length < 1e-9 {
        // Encima justo: el vector normalizado de vanilla es nulo y el ángulo es 90°.
        return damage.max(0.0);
    }
    let yaw = f64::from(look_yaw).to_radians();
    // `calculateViewVector(0, yaw)`: (-sin, 0, cos).
    let (view_x, view_z) = (-yaw.sin(), yaw.cos());
    let dot = ((dx * view_x + dz * view_z) / length).clamp(-1.0, 1.0);
    if dot.acos() > BLOCKING_ANGLE_DEGREES.to_radians() {
        0.0
    } else {
        damage.max(0.0)
    }
}

/// Desgaste del escudo al parar (`ItemDamageFunction(3, 1, 1)`): nada por debajo de 3.
pub fn wear_from_block(blocked: f32) -> i32 {
    if blocked < 3.0 {
        0
    } else {
        (1.0 + blocked).floor() as i32
    }
}

/// Tics que queda inútil el escudo golpeado con un arma que lo desactiva.
pub fn disable_ticks(seconds: f32) -> u32 {
    if seconds > 0.0 {
        (seconds * 20.0).round() as u32
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shield_covers_the_front_half() {
        // Mirando al sur (yaw 0, +z): lo de delante se para, lo de detrás no.
        let at = (0.0, 64.0, 0.0);
        assert_eq!(blocked_damage(6.0, 0.0, at, Some((0.0, 64.0, 3.0))), 6.0);
        assert_eq!(blocked_damage(6.0, 0.0, at, Some((2.0, 64.0, 0.5))), 6.0);
        assert_eq!(blocked_damage(6.0, 0.0, at, Some((0.0, 64.0, -3.0))), 0.0);
        // Mirando al oeste (yaw 90, -x).
        assert_eq!(blocked_damage(6.0, 90.0, at, Some((-3.0, 64.0, 0.0))), 6.0);
        assert_eq!(blocked_damage(6.0, 90.0, at, None), 0.0);
    }

    #[test]
    fn small_hits_do_not_wear_the_shield_and_axes_disable_it_for_five_seconds() {
        assert_eq!(wear_from_block(2.5), 0);
        assert_eq!(wear_from_block(3.0), 4);
        assert_eq!(disable_ticks(5.0), 100);
        assert_eq!(disable_ticks(0.0), 0);
    }
}
