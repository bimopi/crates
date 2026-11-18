//! Experiencia del jugador (`Player.giveExperiencePoints` y compañía): la que dan
//! el horno, la piedra de afilar y el resto, y la que gastan el yunque y la mesa de
//! encantamientos.

/// La experiencia del jugador es una sola, la de `domain::experience` (la de los
/// orbes de la fase 3); aquí se reexporta para el yunque, el horno y la mesa.
pub use crate::domain::experience::Experience;

/// `getXpNeededForNextLevel`.
pub fn points_for_next_level(level: i32) -> i32 {
    crate::domain::experience::needed_for_next(level)
}

/// `ExperienceOrb.award` del horno: `amount * experience` con la parte fraccionaria
/// al azar (`Mth.floor` + probabilidad del resto).
pub fn furnace_experience(count: i32, experience_per_item: f32, roll: f32) -> i32 {
    let total = count as f32 * experience_per_item;
    let whole = total.floor() as i32;
    let fraction = total - total.floor();
    if fraction != 0.0 && roll < fraction {
        whole + 1
    } else {
        whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_fill_levels_like_vanilla() {
        let mut xp = Experience::default();
        xp.add_points(7);
        assert_eq!(xp.level, 1);
        assert!(xp.progress.abs() < 1e-6);
        xp.add_points(4);
        assert_eq!(xp.level, 1);
        assert!((xp.progress - 4.0 / 9.0).abs() < 1e-6);
        assert_eq!(xp.total, 11);
        xp.spend_levels(5);
        assert_eq!((xp.level, xp.total), (0, 0));
        assert_eq!(points_for_next_level(30), 112);
    }

    #[test]
    fn furnace_rounds_the_fraction_by_chance() {
        assert_eq!(furnace_experience(10, 0.7, 0.9), 7);
        assert_eq!(furnace_experience(1, 0.35, 0.1), 1);
        assert_eq!(furnace_experience(1, 0.35, 0.5), 0);
    }
}
