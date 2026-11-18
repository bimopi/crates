//! Reglas de aparición natural: la luz de los monstruos, el tope por tipo y la
//! desaparición por distancia (`NaturalSpawner`, `Monster.isDarkEnoughToSpawn`, `Mob.checkDespawn`).

use super::{MobKind, MAX_MONSTERS, MONSTERS_PER_PLAYER};

/// `Monster.isDarkEnoughToSpawn` del Overworld: la luz del cielo pasa un sorteo sobre 32,
/// la de bloques debe ser 0 y el brillo con el cielo oscurecido no pasa de un sorteo 0..=7.
/// `sky_roll` es `nextInt(32)` y `light_roll` es la muestra uniforme 0..=7.
pub fn dark_enough(sky: u8, block: u8, sky_darken: i32, sky_roll: i32, light_roll: i32) -> bool {
    if i32::from(sky) > sky_roll {
        return false;
    }
    if block > 0 {
        return false;
    }
    let brightness = (i32::from(sky) - sky_darken).max(i32::from(block)).max(0);
    brightness <= light_roll
}

/// Tope de monstruos naturales para tantos jugadores.
pub fn monster_cap(players: usize) -> usize {
    (players * MONSTERS_PER_PLAYER).min(MAX_MONSTERS)
}

/// Elige un monstruo con los pesos de `MobKind::MONSTERS`; `roll` está en `[0, 1)`.
pub fn pick_monster(roll: f64) -> MobKind {
    let total: u32 = MobKind::MONSTERS.iter().map(|(_, weight)| weight).sum();
    let mut left = (roll.clamp(0.0, 0.999_999) * f64::from(total)) as u32;
    for (kind, weight) in MobKind::MONSTERS {
        if left < weight {
            return kind;
        }
        left -= weight;
    }
    MobKind::Zombie
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monsters_need_darkness() {
        // Una cueva sin luz siempre vale.
        assert!(dark_enough(0, 0, 0, 0, 0));
        // Una antorcha cerca lo impide.
        assert!(!dark_enough(0, 1, 0, 31, 7));
        // Cielo abierto de día: el sorteo de 32 casi nunca deja y el brillo tampoco.
        assert!(!dark_enough(15, 0, 0, 31, 7));
        // De noche el cielo pesa 15 - 11 = 4.
        assert!(dark_enough(15, 0, 11, 20, 5));
        assert!(!dark_enough(15, 0, 11, 20, 3));
    }

    #[test]
    fn the_cap_grows_with_players_and_weights_pick_every_monster() {
        assert_eq!(monster_cap(0), 0);
        assert_eq!(monster_cap(1), 35);
        assert_eq!(monster_cap(5), 70);
        let mut seen = std::collections::HashSet::new();
        for step in 0..405 {
            seen.insert(pick_monster(f64::from(step) / 405.0));
        }
        assert_eq!(seen.len(), 5);
        assert_eq!(pick_monster(0.0), MobKind::Spider);
        assert_eq!(pick_monster(0.999), MobKind::Enderman);
    }
}
