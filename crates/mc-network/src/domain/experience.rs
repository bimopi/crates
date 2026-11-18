//! Experiencia del jugador y orbes (`Player.giveExperiencePoints`, `ExperienceOrb`).

/// Id del tipo de entidad del orbe de experiencia en 26.3.
pub const ORB_ENTITY_TYPE: i32 = 50;
/// Un orbe que nadie recoge desaparece a los cinco minutos.
pub const ORB_LIFETIME_TICKS: u32 = 6_000;
/// El orbe va hacia el jugador más cercano a menos de 8 bloques.
pub const ORB_FOLLOW_DISTANCE: f64 = 8.0;
/// Se recoge al tocar al jugador (caja del jugador ampliada).
pub const ORB_PICKUP_DISTANCE: f64 = 1.5;
/// Tics entre dos orbes recogidos por el mismo jugador (`takeXpDelay`).
pub const PICKUP_DELAY_TICKS: u32 = 2;

/// Nivel, progreso de la barra (0..1) y total de puntos del jugador.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Experience {
    pub level: i32,
    pub progress: f32,
    pub total: i32,
}

/// Puntos que faltan para pasar del nivel `level` al siguiente.
pub fn needed_for_next(level: i32) -> i32 {
    if level >= 30 {
        112 + (level - 30) * 9
    } else if level >= 15 {
        37 + (level - 15) * 5
    } else {
        7 + level * 2
    }
}

impl Experience {
    /// `giveExperiencePoints`: suma (o resta) puntos y sube o baja de nivel.
    pub fn add_points(&mut self, points: i32) {
        self.progress += points as f32 / needed_for_next(self.level) as f32;
        self.total = self.total.saturating_add(points).max(0);
        while self.progress < 0.0 {
            let remaining = self.progress * needed_for_next(self.level) as f32;
            if self.level > 0 {
                self.level -= 1;
                self.progress = 1.0 + remaining / needed_for_next(self.level) as f32;
            } else {
                self.progress = 0.0;
            }
        }
        while self.progress >= 1.0 {
            self.progress = (self.progress - 1.0) * needed_for_next(self.level) as f32;
            self.level += 1;
            self.progress /= needed_for_next(self.level) as f32;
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

    /// Lo que suelta el jugador al morir (`getBaseExperienceReward`): 7 por nivel, hasta 100.
    pub fn death_drop(&self) -> i32 {
        (self.level * 7).min(100)
    }
}

/// `ExperienceOrb.getExperienceValue`: el mayor tamaño de orbe que cabe en `amount`.
pub fn orb_value(amount: i32) -> i32 {
    const SIZES: [i32; 11] = [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3, 1];
    SIZES
        .into_iter()
        .find(|size| amount >= *size)
        .unwrap_or(1)
}

/// Reparte `amount` puntos en orbes como `ExperienceOrb.award`.
pub fn split_into_orbs(mut amount: i32) -> Vec<i32> {
    let mut out = Vec::new();
    while amount > 0 {
        let value = orb_value(amount);
        amount -= value;
        out.push(value);
    }
    out
}

/// Un orbe en el mundo: se mueve hacia el jugador más cercano y se recoge al tocarlo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExperienceOrb {
    pub entity_id: i32,
    pub value: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
    pub age: u32,
}

impl ExperienceOrb {
    pub fn new(entity_id: i32, value: i32, x: f64, y: f64, z: f64) -> Self {
        Self {
            entity_id,
            value,
            x,
            y,
            z,
            vx: 0.0,
            vy: 0.2,
            vz: 0.0,
            age: 0,
        }
    }

    /// Un tic de `ExperienceOrb.tick` simplificado: gravedad, rozamiento, ir hacia el
    /// jugador más cercano y apoyarse en el suelo (`floor` es la altura del suelo bajo él).
    pub fn step(&mut self, nearest: Option<(f64, f64, f64)>, floor: Option<f64>) {
        self.age += 1;
        self.vy -= 0.03;
        if let Some((px, py, pz)) = nearest {
            let (dx, dy, dz) = (px - self.x, py + 0.9 - self.y, pz - self.z);
            let distance_sq = dx * dx + dy * dy + dz * dz;
            if distance_sq < ORB_FOLLOW_DISTANCE * ORB_FOLLOW_DISTANCE && distance_sq > 1e-9 {
                let distance = distance_sq.sqrt();
                let pull = 1.0 - distance / ORB_FOLLOW_DISTANCE;
                let pull = pull * pull * 0.1;
                self.vx += dx / distance * pull;
                self.vy += dy / distance * pull;
                self.vz += dz / distance * pull;
            }
        }
        self.x += self.vx;
        self.y += self.vy;
        self.z += self.vz;
        if let Some(floor) = floor {
            if self.y < floor {
                self.y = floor;
                self.vy *= -0.5;
                self.vx *= 0.6;
                self.vz *= 0.6;
            }
        }
        self.vx *= 0.98;
        self.vy *= 0.98;
        self.vz *= 0.98;
    }

    pub fn touches(&self, feet: (f64, f64, f64)) -> bool {
        let (dx, dy, dz) = (feet.0 - self.x, feet.1 + 0.9 - self.y, feet.2 - self.z);
        dx * dx + dz * dz <= ORB_PICKUP_DISTANCE * ORB_PICKUP_DISTANCE && dy.abs() <= 1.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_need_vanilla_points() {
        assert_eq!(needed_for_next(0), 7);
        assert_eq!(needed_for_next(15), 37);
        assert_eq!(needed_for_next(30), 112);
        let mut xp = Experience::default();
        xp.add_points(7);
        assert_eq!(xp.level, 1);
        assert!(xp.progress.abs() < 1e-6);
        xp.add_points(4);
        assert_eq!(xp.level, 1);
        assert!((xp.progress - 4.0 / 9.0).abs() < 1e-6);
        assert_eq!(xp.total, 11);
    }

    #[test]
    fn a_big_award_climbs_several_levels() {
        let mut xp = Experience::default();
        // Del 0 al 30 hacen falta 1395 puntos.
        xp.add_points(1395);
        assert_eq!(xp.level, 30);
        assert!(xp.progress < 0.01);
        assert_eq!(xp.death_drop(), 100);
        let mut low = Experience {
            level: 3,
            ..Experience::default()
        };
        assert_eq!(low.death_drop(), 21);
        low.add_points(-20);
        assert!(low.level < 3);
    }

    #[test]
    fn orbs_split_like_vanilla() {
        assert_eq!(split_into_orbs(5), vec![3, 1, 1]);
        assert_eq!(split_into_orbs(10), vec![7, 3]);
        assert_eq!(split_into_orbs(100).iter().sum::<i32>(), 100);
        assert_eq!(orb_value(2500), 2477);
    }

    #[test]
    fn an_orb_drifts_to_a_close_player_and_rests_on_the_floor() {
        let mut orb = ExperienceOrb::new(1, 3, 0.0, 64.0, 0.0);
        for _ in 0..40 {
            orb.step(Some((3.0, 64.0, 0.0)), Some(64.0));
        }
        assert!(orb.x > 1.0, "se acerca: {}", orb.x);
        assert!(orb.y >= 64.0);
        assert!(!orb.touches((30.0, 64.0, 0.0)));
    }
}
