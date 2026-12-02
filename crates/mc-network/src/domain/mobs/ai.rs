//! IA sencilla de objetivos (`Goal` de vanilla reducido a reglas puras): elegir a quién
//! perseguir, cuándo pegar, cuándo disparar, la mecha del creeper, la mirada que enfada
//! al enderman y el reloj del cielo que decide el día y la noche.

use super::{Mob, MobKind, MobTarget, Temper};

/// Tics entre dos golpes cuerpo a cuerpo (`MeleeAttackGoal`: 20).
pub const MELEE_COOLDOWN: u32 = 20;
/// Tics entre flechas del esqueleto: 40 en fácil y normal, 20 en difícil.
pub fn bow_cooldown(difficulty: i32) -> u32 {
    if difficulty >= 3 {
        20
    } else {
        40
    }
}
/// El esqueleto dispara a menos de 15 bloques (`RangedBowAttackGoal`).
pub const BOW_RANGE: f64 = 15.0;
/// Fuerza de la flecha del esqueleto (`AbstractSkeleton.performRangedAttack`).
pub const SKELETON_ARROW_POWER: f64 = 1.6;
/// El creeper empieza a hincharse a 3 bloques y se calma a 7 (`SwellGoal`).
pub const CREEPER_START: f64 = 3.0;
pub const CREEPER_CANCEL: f64 = 7.0;
/// Tics de mecha del creeper y radio de su explosión.
pub const CREEPER_FUSE: i32 = 30;
pub const CREEPER_RADIUS: f32 = 3.0;

/// Oscurecimiento del cielo (0 de día, 11 de noche) según la hora del mundo, con la
/// curva clásica de `DimensionType.timeOfDay` y `Level.getSkyDarken`.
pub fn sky_darken(time: i64) -> i32 {
    let day = (time.rem_euclid(24_000)) as f64 / 24_000.0 - 0.25;
    let fraction = day - day.floor();
    let eased = 0.5 - (fraction * std::f64::consts::PI).cos() / 2.0;
    let angle = (fraction * 2.0 + eased) / 3.0;
    let light = 1.0 - ((angle * std::f64::consts::TAU).cos() * 2.0 + 0.5);
    (light.clamp(0.0, 1.0) * 11.0) as i32
}

/// De día según `Level.isBrightOutside` (oscurecimiento por debajo de 4).
pub fn is_day(time: i64) -> bool {
    sky_darken(time) < 4
}

/// Daño de una criatura a un jugador según la dificultad (`Player.hurtServer` con
/// `scalesWithDifficulty`): nada en pacífico, la mitad + 1 en fácil, ×1,5 en difícil.
pub fn scale_for_difficulty(damage: f32, difficulty: i32) -> f32 {
    match difficulty {
        0 => 0.0,
        1 => (damage / 2.0 + 1.0).min(damage),
        3 => damage * 1.5,
        _ => damage,
    }
}

fn horizontal_distance_sq(mob: &Mob, target: &MobTarget) -> f64 {
    let (dx, dz) = (target.x - mob.x, target.z - mob.z);
    dx * dx + dz * dz
}

fn distance_sq(mob: &Mob, target: &MobTarget) -> f64 {
    let dy = if target.y.is_nan() {
        0.0
    } else {
        target.y - mob.y
    };
    horizontal_distance_sq(mob, target) + dy * dy
}

/// ¿Quiere esta criatura perseguir a alguien ahora? La araña es neutral de día y el
/// enderman solo si lo provocan.
pub fn wants_to_hunt(mob: &Mob, day: bool) -> bool {
    match mob.kind.stats().temper {
        Temper::Passive => false,
        Temper::Neutral => mob.provoked_by.is_some(),
        Temper::Hostile => !(mob.kind == MobKind::Spider && day) || mob.provoked_by.is_some(),
    }
}

/// Elige objetivo: el que la provocó si sigue a tiro, o el jugador vulnerable más cercano.
pub fn choose_target(mob: &Mob, players: &[MobTarget], day: bool) -> Option<i32> {
    if !wants_to_hunt(mob, day) {
        return None;
    }
    let range = mob.kind.stats().follow_range;
    let in_range =
        |player: &&MobTarget| player.vulnerable && distance_sq(mob, player) <= range * range;
    if let Some(provoker) = mob.provoked_by {
        if let Some(player) = players
            .iter()
            .find(|player| player.entity_id == provoker)
            .filter(in_range)
        {
            return Some(player.entity_id);
        }
        if mob.kind.stats().temper == Temper::Neutral {
            return None;
        }
    }
    // Los hostiles buscan a menos de 16 bloques aunque luego sigan hasta su alcance.
    let notice = range.min(16.0);
    players
        .iter()
        .filter(|player| player.vulnerable && distance_sq(mob, player) <= notice * notice)
        .min_by(|a, b| distance_sq(mob, a).total_cmp(&distance_sq(mob, b)))
        .map(|player| player.entity_id)
}

/// ¿El objetivo está al alcance de un golpe? (`Mob.isWithinMeleeAttackRange`: la caja
/// de la criatura ampliada ~0,83 bloques toca la del jugador.)
pub fn in_melee_reach(mob: &Mob, target: &MobTarget) -> bool {
    let (width, height) = mob.size();
    let reach = width / 2.0 + 0.828 + 0.3;
    let (dx, dz) = ((target.x - mob.x).abs(), (target.z - mob.z).abs());
    let dy = target.y - mob.y;
    dx <= reach && dz <= reach && dy > -1.8 - 0.5 && dy < height + 0.5
}

/// Distancia al objetivo, para el arco y la mecha.
pub fn distance(mob: &Mob, target: &MobTarget) -> f64 {
    distance_sq(mob, target).sqrt()
}

/// Dirección (normalizada en el plano) hacia un punto.
pub fn heading(from: (f64, f64), to: (f64, f64)) -> Option<(f64, f64)> {
    let (dx, dz) = (to.0 - from.0, to.1 - from.1);
    let length = dx.hypot(dz);
    (length > 1e-6).then(|| (dx / length, dz / length))
}

/// Giro de Minecraft para mirar en la dirección `(dx, dz)`.
pub fn yaw_towards(dx: f64, dz: f64) -> f32 {
    (-dx).atan2(dz).to_degrees() as f32
}

/// El jugador mira a la cabeza del enderman (`EnderMan.isBeingStaredBy` sin calabaza).
pub fn stared_at(mob: &Mob, player: &MobTarget) -> bool {
    if player.y.is_nan() {
        return false;
    }
    let yaw = f64::from(player.yaw).to_radians();
    let pitch = f64::from(player.pitch).to_radians();
    let view = (
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    );
    let eye = (player.x, player.y + 1.62, player.z);
    let head = (mob.x, mob.y + 2.55, mob.z);
    let to = (head.0 - eye.0, head.1 - eye.1, head.2 - eye.2);
    let length = (to.0 * to.0 + to.1 * to.1 + to.2 * to.2).sqrt();
    if !(1e-6..=64.0).contains(&length) {
        return false;
    }
    let dot = (view.0 * to.0 + view.1 * to.1 + view.2 * to.2) / length;
    dot > 1.0 - 0.025 / length
}

/// Dirección de la flecha de un esqueleto hacia su objetivo, con la caída compensada
/// como `performRangedAttack` (apunta a un tercio de la altura y sube un 20 % de la distancia).
pub fn aim_arrow(from: (f64, f64, f64), target: &MobTarget) -> (f64, f64, f64) {
    let target_y = target.y + 1.8 / 3.0;
    let (dx, dz) = (target.x - from.0, target.z - from.2);
    let horizontal = dx.hypot(dz);
    (dx, target_y - from.1 + horizontal * 0.2, dz)
}

/// Imprecisión del disparo del esqueleto (`14 - dificultad * 4`).
pub fn skeleton_inaccuracy(difficulty: i32) -> f64 {
    f64::from(14 - difficulty * 4)
}

/// La mecha del creeper avanza con el objetivo cerca y retrocede si se aleja.
pub fn creeper_swell(current: i32, distance_to_target: Option<f64>) -> i32 {
    match distance_to_target {
        Some(distance) if distance < CREEPER_START => (current + 1).min(CREEPER_FUSE),
        Some(distance) if distance <= CREEPER_CANCEL && current > 0 => {
            (current + 1).min(CREEPER_FUSE)
        }
        _ => (current - 1).max(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: i32, x: f64, z: f64) -> MobTarget {
        MobTarget {
            entity_id: id,
            x,
            y: 64.0,
            z,
            yaw: 0.0,
            pitch: 0.0,
            vulnerable: true,
        }
    }

    #[test]
    fn noon_is_day_and_midnight_is_dark() {
        assert_eq!(sky_darken(6_000), 0);
        assert_eq!(sky_darken(18_000), 11);
        assert!(is_day(1_000));
        assert!(!is_day(14_000));
    }

    #[test]
    fn difficulty_scales_mob_damage() {
        assert_eq!(scale_for_difficulty(3.0, 0), 0.0);
        assert_eq!(scale_for_difficulty(3.0, 1), 2.5);
        assert_eq!(scale_for_difficulty(1.0, 1), 1.0);
        assert_eq!(scale_for_difficulty(3.0, 2), 3.0);
        assert_eq!(scale_for_difficulty(3.0, 3), 4.5);
    }

    #[test]
    fn a_zombie_hunts_the_nearest_vulnerable_player() {
        let zombie = Mob::new(1, MobKind::Zombie, 0.0, 64.0, 0.0);
        let mut far = player(10, 12.0, 0.0);
        let near = player(11, 5.0, 0.0);
        assert_eq!(choose_target(&zombie, &[far, near], false), Some(11));
        let mut creative = near;
        creative.vulnerable = false;
        assert_eq!(choose_target(&zombie, &[far, creative], false), Some(10));
        far.x = 40.0;
        assert_eq!(choose_target(&zombie, &[far], false), None);
        let cow = Mob::new(2, MobKind::Cow, 0.0, 64.0, 0.0);
        assert_eq!(choose_target(&cow, &[near], false), None);
    }

    #[test]
    fn spiders_leave_players_alone_by_day_unless_provoked() {
        let mut spider = Mob::new(1, MobKind::Spider, 0.0, 64.0, 0.0);
        let target = player(10, 4.0, 0.0);
        assert_eq!(choose_target(&spider, &[target], true), None);
        assert_eq!(choose_target(&spider, &[target], false), Some(10));
        spider.provoked_by = Some(10);
        assert_eq!(choose_target(&spider, &[target], true), Some(10));
        let enderman = Mob::new(2, MobKind::Enderman, 0.0, 64.0, 0.0);
        assert_eq!(choose_target(&enderman, &[target], false), None);
    }

    #[test]
    fn melee_reach_is_about_a_block_and_a_half() {
        let zombie = Mob::new(1, MobKind::Zombie, 0.0, 64.0, 0.0);
        assert!(in_melee_reach(&zombie, &player(1, 1.2, 0.0)));
        assert!(!in_melee_reach(&zombie, &player(1, 2.5, 0.0)));
    }

    #[test]
    fn looking_at_an_endermans_head_provokes_it() {
        let enderman = Mob::new(1, MobKind::Enderman, 0.0, 64.0, 10.0);
        let mut looking = player(1, 0.0, 0.0);
        // Mirando al sur (+z), un poco hacia arriba para dar con la cabeza.
        looking.pitch = -(0.93f64.atan2(10.0).to_degrees()) as f32;
        assert!(stared_at(&enderman, &looking));
        let mut away = looking;
        away.yaw = 180.0;
        assert!(!stared_at(&enderman, &away));
    }

    #[test]
    fn a_creeper_swells_near_and_calms_far() {
        let mut swell = 0;
        for _ in 0..CREEPER_FUSE {
            swell = creeper_swell(swell, Some(2.0));
        }
        assert_eq!(swell, CREEPER_FUSE);
        assert_eq!(creeper_swell(10, Some(5.0)), 11);
        assert_eq!(creeper_swell(10, Some(9.0)), 9);
        assert_eq!(creeper_swell(0, Some(5.0)), 0);
        assert_eq!(creeper_swell(0, None), 0);
    }

    #[test]
    fn skeletons_aim_above_far_targets() {
        let aim = aim_arrow((0.0, 65.5, 0.0), &player(1, 10.0, 0.0));
        assert!((aim.0 - 10.0).abs() < 1e-9);
        assert!(aim.1 > 0.0);
        assert_eq!(skeleton_inaccuracy(2), 6.0);
        assert_eq!(bow_cooldown(3), 20);
    }
}
