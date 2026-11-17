//! Experiencia del jugador (`Player.giveExperiencePoints` y compañía): la que dan
//! el horno, la piedra de afilar y el resto, y la que gastan el yunque y la mesa de
//! encantamientos.

/// Nivel, avance dentro del nivel (0..1) y puntos totales.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Experience {
    pub level: i32,
    pub progress: f32,
    pub total: i32,
}

/// `getXpNeededForNextLevel`.
pub fn points_for_next_level(level: i32) -> i32 {
    if level >= 30 {
        112 + (level - 30) * 9
    } else if level >= 15 {
        37 + (level - 15) * 5
    } else {
        7 + level * 2
    }
}

impl Experience {
    /// `giveExperiencePoints`.
    pub fn add_points(&mut self, points: i32) {
        self.progress += points as f32 / points_for_next_level(self.level) as f32;
        self.total = self.total.saturating_add(points).max(0);
        while self.progress < 0.0 {
            let lost = self.progress * points_for_next_level(self.level) as f32;
            if self.level > 0 {
                self.add_levels(-1);
                self.progress = 1.0 + lost / points_for_next_level(self.level) as f32;
            } else {
                self.add_levels(-1);
                self.progress = 0.0;
            }
        }
        while self.progress >= 1.0 {
            self.progress = (self.progress - 1.0) * points_for_next_level(self.level) as f32;
            self.add_levels(1);
            self.progress /= points_for_next_level(self.level) as f32;
        }
    }

    /// `giveExperienceLevels`.
    pub fn add_levels(&mut self, levels: i32) {
        self.level = self.level.saturating_add(levels);
        if self.level < 0 {
            self.level = 0;
            self.progress = 0.0;
            self.total = 0;
        }
    }

    /// `onEnchantmentPerformed` y el yunque: se gastan niveles enteros.
    pub fn spend_levels(&mut self, levels: i32) {
        self.add_levels(-levels);
    }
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
