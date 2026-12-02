//! Proyectiles: flecha, bola de nieve, huevo y perla de ender (`AbstractArrow`,
//! `ThrowableProjectile`, `BowItem`). La física es pura; el mundo decide a quién toca.

use super::BlockCoord;

/// Tipo de entidad de cada proyectil en el registro de 26.3.
pub const ARROW_ENTITY_TYPE: i32 = 6;
pub const SNOWBALL_ENTITY_TYPE: i32 = 123;
pub const EGG_ENTITY_TYPE: i32 = 40;
pub const ENDER_PEARL_ENTITY_TYPE: i32 = 45;

/// Daño base de la flecha (`AbstractArrow.baseDamage`).
pub const ARROW_BASE_DAMAGE: f64 = 2.0;
/// Una flecha clavada desaparece al minuto (`AbstractArrow.life` 1200).
pub const ARROW_GROUND_LIFE: u32 = 1_200;
/// Un proyectil que no toca nada en este tiempo se quita (un minuto en el aire).
pub const MAX_FLIGHT_TICKS: u32 = 1_200;
/// Daño de la perla al llegar (`ThrownEnderpearl.onHit`: 5 de caída).
pub const ENDER_PEARL_DAMAGE: f32 = 5.0;
/// Fuerza al lanzar una bola de nieve, un huevo o una perla (`ThrowableItem`: 1,5).
pub const THROW_POWER: f64 = 1.5;
/// Tics de carga del arco para el tiro completo.
pub const BOW_FULL_CHARGE_TICKS: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectileKind {
    Arrow,
    Snowball,
    Egg,
    EnderPearl,
}

impl ProjectileKind {
    pub fn entity_type(self) -> i32 {
        match self {
            Self::Arrow => ARROW_ENTITY_TYPE,
            Self::Snowball => SNOWBALL_ENTITY_TYPE,
            Self::Egg => EGG_ENTITY_TYPE,
            Self::EnderPearl => ENDER_PEARL_ENTITY_TYPE,
        }
    }

    /// Gravedad por tic: 0,05 la flecha y 0,03 lo que se lanza a mano.
    pub fn gravity(self) -> f64 {
        match self {
            Self::Arrow => 0.05,
            _ => 0.03,
        }
    }

    /// El objeto que se lanza para este proyectil, por nombre.
    pub fn from_item_name(name: &str) -> Option<ProjectileKind> {
        match name {
            "snowball" => Some(Self::Snowball),
            "egg" | "blue_egg" | "brown_egg" => Some(Self::Egg),
            "ender_pearl" => Some(Self::EnderPearl),
            _ => None,
        }
    }

    pub fn throw_sound(self) -> &'static str {
        match self {
            Self::Arrow => "minecraft:entity.arrow.shoot",
            Self::Snowball => "minecraft:entity.snowball.throw",
            Self::Egg => "minecraft:entity.egg.throw",
            Self::EnderPearl => "minecraft:entity.ender_pearl.throw",
        }
    }
}

/// Quién lanzó el proyectil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shooter {
    Player(i32),
    Mob(i32),
    Nobody,
}

impl Shooter {
    pub fn entity_id(self) -> Option<i32> {
        match self {
            Self::Player(id) | Self::Mob(id) => Some(id),
            Self::Nobody => None,
        }
    }
}

/// Un proyectil en vuelo o clavado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projectile {
    pub entity_id: i32,
    pub kind: ProjectileKind,
    pub shooter: Shooter,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub velocity: (f64, f64, f64),
    /// La flecha clavada en un bloque: ya no se mueve y se puede recoger.
    pub in_ground: bool,
    pub critical: bool,
    /// Se recoge como objeto (las del arco en supervivencia sí; las de esqueleto no).
    pub pickup: bool,
    pub age: u32,
    pub damage: f64,
    /// Poder: se suma después de `arrow_damage` (`power.json`).
    pub enchant_damage: f32,
    /// Empuje del arco (`punch.json`).
    pub punch: i32,
    /// Llama: tics de fuego al acertar (`flame.json`).
    pub ignite_ticks: i32,
}

impl Projectile {
    pub fn new(
        entity_id: i32,
        kind: ProjectileKind,
        shooter: Shooter,
        position: (f64, f64, f64),
        velocity: (f64, f64, f64),
    ) -> Self {
        Self {
            entity_id,
            kind,
            shooter,
            x: position.0,
            y: position.1,
            z: position.2,
            velocity,
            in_ground: false,
            critical: false,
            pickup: false,
            age: 0,
            damage: ARROW_BASE_DAMAGE,
            enchant_damage: 0.0,
            punch: 0,
            ignite_ticks: 0,
        }
    }

    pub fn position(&self) -> (f64, f64, f64) {
        (self.x, self.y, self.z)
    }

    pub fn speed(&self) -> f64 {
        let (x, y, z) = self.velocity;
        (x * x + y * y + z * z).sqrt()
    }

    /// Giro y cabeceo de la flecha según su velocidad (`updateRotation`).
    pub fn rotation(&self) -> (f32, f32) {
        let (x, y, z) = self.velocity;
        let horizontal = x.hypot(z);
        (
            x.atan2(z).to_degrees() as f32,
            y.atan2(horizontal).to_degrees() as f32,
        )
    }

    /// Daño de la flecha al tocar: `ceil(velocidad · daño base)`, y el crítico suma
    /// hasta la mitad más dos (`AbstractArrow.onHitEntity`). `roll` está en `[0, 1)`.
    pub fn arrow_damage(&self, roll: f64) -> f32 {
        let base = (self.speed() * self.damage)
            .clamp(0.0, i32::MAX as f64)
            .ceil() as i64;
        let mut damage = base;
        if self.critical {
            let bonus = (roll * (base / 2 + 2) as f64) as i64;
            damage = (damage + bonus).min(i32::MAX as i64);
        }
        damage as f32
    }
}

/// Qué tocó un proyectil en su tic.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Impact {
    /// Sigue volando.
    None,
    /// Tocó un bloque en esa posición (la de justo antes de entrar).
    Block((f64, f64, f64)),
    /// Tocó una entidad (el llamante sabe cuál) en esa posición.
    Entity(i32, (f64, f64, f64)),
}

/// Mueve el proyectil un tic. `entity_at` dice qué entidad hay en un punto (sin contar
/// al tirador en sus primeros tics); `solid` qué bloques paran. Recorre el tramo en
/// pasos cortos para no atravesar paredes ni criaturas a toda velocidad.
pub fn step(
    projectile: &mut Projectile,
    solid: impl Fn(BlockCoord) -> bool,
    entity_at: impl Fn((f64, f64, f64)) -> Option<i32>,
) -> Impact {
    projectile.age += 1;
    if projectile.in_ground {
        return Impact::None;
    }
    let (vx, vy, vz) = projectile.velocity;
    let distance = (vx * vx + vy * vy + vz * vz).sqrt();
    let steps = (distance / 0.2).ceil().max(1.0) as i32;
    let mut previous = projectile.position();
    for step in 1..=steps {
        let t = f64::from(step) / f64::from(steps);
        let at = (
            projectile.x + vx * t,
            projectile.y + vy * t,
            projectile.z + vz * t,
        );
        if let Some(entity) = entity_at(at) {
            projectile.x = at.0;
            projectile.y = at.1;
            projectile.z = at.2;
            return Impact::Entity(entity, at);
        }
        let cell = BlockCoord::new(
            at.0.floor() as i32,
            at.1.floor() as i32,
            at.2.floor() as i32,
        );
        if solid(cell) {
            projectile.x = previous.0;
            projectile.y = previous.1;
            projectile.z = previous.2;
            return Impact::Block(previous);
        }
        previous = at;
    }
    projectile.x += vx;
    projectile.y += vy;
    projectile.z += vz;
    let drag = 0.99;
    projectile.velocity = (vx * drag, vy * drag - projectile.kind.gravity(), vz * drag);
    Impact::None
}

/// `BowItem.getPowerForTime`: fuerza del tiro según los tics de carga.
pub fn bow_power(charge_ticks: f32) -> f32 {
    let t = charge_ticks / BOW_FULL_CHARGE_TICKS;
    ((t * t + t * 2.0) / 3.0).min(1.0)
}

/// Velocidad inicial al disparar mirando a `(yaw, pitch)` con fuerza `power`
/// (`Projectile.shootFromRotation` sin la desviación aleatoria).
pub fn launch_velocity(yaw: f32, pitch: f32, power: f64) -> (f64, f64, f64) {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    (
        -yaw.sin() * pitch.cos() * power,
        -pitch.sin() * power,
        yaw.cos() * pitch.cos() * power,
    )
}

/// `Projectile.shoot`: normaliza la dirección, la desvía con `gaussians` (tres muestras
/// normales) por `0,0075 · imprecisión` y la escala por la fuerza.
pub fn aimed_velocity(
    direction: (f64, f64, f64),
    power: f64,
    inaccuracy: f64,
    gaussians: [f64; 3],
) -> (f64, f64, f64) {
    let length =
        (direction.0 * direction.0 + direction.1 * direction.1 + direction.2 * direction.2).sqrt();
    if length < 1e-9 {
        return (0.0, 0.0, 0.0);
    }
    let spread = 0.0075 * inaccuracy;
    (
        (direction.0 / length + gaussians[0] * spread) * power,
        (direction.1 / length + gaussians[1] * spread) * power,
        (direction.2 / length + gaussians[2] * spread) * power,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bow_needs_a_second_for_full_power() {
        assert_eq!(bow_power(0.0), 0.0);
        assert!((bow_power(10.0) - (0.25 + 1.0) / 3.0).abs() < 1e-6);
        assert_eq!(bow_power(20.0), 1.0);
        assert_eq!(bow_power(60.0), 1.0);
    }

    #[test]
    fn a_full_shot_deals_six_to_ten_damage() {
        let mut arrow = Projectile::new(
            1,
            ProjectileKind::Arrow,
            Shooter::Player(2),
            (0.0, 0.0, 0.0),
            (3.0, 0.0, 0.0),
        );
        assert_eq!(arrow.arrow_damage(0.0), 6.0);
        arrow.critical = true;
        assert_eq!(arrow.arrow_damage(0.0), 6.0);
        assert_eq!(arrow.arrow_damage(0.99), 10.0);
    }

    #[test]
    fn arrows_fall_and_stop_on_blocks() {
        let floor = |cell: BlockCoord| cell.y < 64;
        let mut arrow = Projectile::new(
            1,
            ProjectileKind::Arrow,
            Shooter::Nobody,
            (0.5, 70.0, 0.5),
            launch_velocity(0.0, 0.0, 3.0),
        );
        let mut impact = Impact::None;
        for _ in 0..200 {
            impact = step(&mut arrow, floor, |_| None);
            if impact != Impact::None {
                break;
            }
        }
        match impact {
            Impact::Block(at) => {
                assert!(at.1 >= 64.0 && at.1 < 64.3, "{at:?}");
                assert!(at.2 > 5.0, "voló hacia +z: {at:?}");
            }
            other => panic!("no tocó el suelo: {other:?}"),
        }
    }

    #[test]
    fn a_fast_projectile_does_not_skip_an_entity() {
        let mut snowball = Projectile::new(
            1,
            ProjectileKind::Snowball,
            Shooter::Nobody,
            (0.0, 65.0, 0.0),
            (0.0, 0.0, 2.5),
        );
        let target = |at: (f64, f64, f64)| ((at.2 - 1.2).abs() < 0.35).then_some(9);
        assert!(matches!(
            step(&mut snowball, |_| false, target),
            Impact::Entity(9, _)
        ));
    }

    #[test]
    fn launch_direction_follows_the_look() {
        let (x, y, z) = launch_velocity(90.0, 0.0, 1.0);
        assert!((x + 1.0).abs() < 1e-9 && y.abs() < 1e-9 && z.abs() < 1e-9);
        let (_, up, _) = launch_velocity(0.0, -90.0, 1.0);
        assert!((up - 1.0).abs() < 1e-9);
        let aimed = aimed_velocity((3.0, 0.0, 4.0), 1.6, 0.0, [0.0; 3]);
        assert!((aimed.0 - 0.96).abs() < 1e-9 && (aimed.2 - 1.28).abs() < 1e-9);
        assert_eq!(
            ProjectileKind::from_item_name("ender_pearl"),
            Some(ProjectileKind::EnderPearl)
        );
    }
}
