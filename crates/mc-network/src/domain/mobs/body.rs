//! Cuerpo de una criatura: gravedad, rozamiento, choques con los bloques y salto
//! (`LivingEntity.travel` simplificado para un mundo de cubos).

use crate::domain::BlockCoord;

/// Gravedad por tic (`Attributes.GRAVITY`).
pub const GRAVITY: f64 = 0.08;
/// Rozamiento vertical por tic.
pub const VERTICAL_DRAG: f64 = 0.98;
/// Rozamiento horizontal en el suelo (bloque normal 0,6 × 0,91) y en el aire.
pub const GROUND_FRICTION: f64 = 0.6 * 0.91;
pub const AIR_FRICTION: f64 = 0.91;
/// Impulso del salto (`getJumpPower`).
pub const JUMP_POWER: f64 = 0.42;
const INSET: f64 = 0.001;

/// Posición, velocidad y apoyo de un cuerpo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub velocity: (f64, f64, f64),
    pub on_ground: bool,
    pub width: f64,
    pub height: f64,
}

/// Qué pasó al mover el cuerpo un tic.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moved {
    /// Chocó de lado: la IA puede saltar o rendirse.
    pub blocked: bool,
    /// Distancia de caída al aterrizar (para el daño de caída).
    pub landed_from: Option<f64>,
}

impl Body {
    fn hits(&self, x: f64, y: f64, z: f64, solid: &impl Fn(BlockCoord) -> bool) -> bool {
        let half = self.width / 2.0 - INSET;
        let (min_x, max_x) = ((x - half).floor() as i32, (x + half).floor() as i32);
        let (min_y, max_y) = (
            (y + INSET).floor() as i32,
            (y + self.height - INSET).floor() as i32,
        );
        let (min_z, max_z) = ((z - half).floor() as i32, (z + half).floor() as i32);
        for bx in min_x..=max_x {
            for by in min_y..=max_y {
                for bz in min_z..=max_z {
                    if solid(BlockCoord::new(bx, by, bz)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Un tic de movimiento. `intent` es la dirección en el plano (normalizada) y la
    /// aceleración por tic que le da la IA; `jump` salta si está en el suelo.
    pub fn step(
        &mut self,
        intent: Option<((f64, f64), f64)>,
        jump: bool,
        solid: impl Fn(BlockCoord) -> bool,
    ) -> Moved {
        let mut moved = Moved::default();
        let (mut vx, mut vy, mut vz) = self.velocity;
        if let Some(((dx, dz), accel)) = intent {
            let accel = if self.on_ground { accel } else { accel * 0.1 };
            vx += dx * accel;
            vz += dz * accel;
        }
        if jump && self.on_ground {
            vy = JUMP_POWER;
        }
        let start_y = self.y;
        // Vertical primero, como `Entity.collide` con el eje Y delante.
        let next_y = self.y + vy;
        if self.hits(self.x, next_y, self.z, &solid) {
            if vy < 0.0 {
                // Apoya en la cara superior del bloque que toca.
                let floor = (next_y + INSET).floor() + 1.0;
                self.y = if self.hits(self.x, floor, self.z, &solid) {
                    self.y
                } else {
                    floor.max(next_y)
                };
                self.on_ground = true;
            } else {
                self.on_ground = false;
            }
            vy = 0.0;
        } else {
            self.y = next_y;
            self.on_ground = vy <= 0.0 && self.hits(self.x, self.y - 0.01, self.z, &solid);
            if self.on_ground {
                vy = 0.0;
            }
        }
        for axis in 0..2 {
            let (nx, nz) = if axis == 0 {
                (self.x + vx, self.z)
            } else {
                (self.x, self.z + vz)
            };
            if !self.hits(nx, self.y, nz, &solid) {
                self.x = nx;
                self.z = nz;
            } else {
                // Todos los bloques son cubos enteros: no hay escalones que subir sin saltar.
                moved.blocked = true;
                if axis == 0 {
                    vx = 0.0;
                } else {
                    vz = 0.0;
                }
            }
        }
        if self.on_ground && start_y > self.y {
            moved.landed_from = Some(start_y - self.y);
        }
        vy = (vy - GRAVITY) * VERTICAL_DRAG;
        if self.on_ground && vy < 0.0 {
            vy = 0.0;
        }
        let friction = if self.on_ground {
            GROUND_FRICTION
        } else {
            AIR_FRICTION
        };
        vx *= friction;
        vz *= friction;
        if vx.abs() < 0.003 {
            vx = 0.0;
        }
        if vz.abs() < 0.003 {
            vz = 0.0;
        }
        self.velocity = (vx, vy, vz);
        moved
    }
}

/// Aceleración por tic en el suelo para andar a `speed` (`moveRelative(speed, zza = speed)`):
/// queda en `speed²`, y la velocidad estable es `speed² / (1 - 0,546)`.
pub fn walk_accel(speed: f64) -> f64 {
    speed * speed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor_at(y: i32) -> impl Fn(BlockCoord) -> bool {
        move |cell: BlockCoord| cell.y < y
    }

    fn body(y: f64) -> Body {
        Body {
            x: 0.5,
            y,
            z: 0.5,
            velocity: (0.0, 0.0, 0.0),
            on_ground: false,
            width: 0.6,
            height: 1.95,
        }
    }

    #[test]
    fn a_body_falls_and_lands_on_the_floor() {
        let mut zombie = body(70.0);
        let mut landed = None;
        for _ in 0..60 {
            if let Some(height) = zombie.step(None, false, floor_at(64)).landed_from {
                landed = Some(height);
            }
        }
        assert_eq!(zombie.y, 64.0);
        assert!(zombie.on_ground);
        assert!(landed.is_some());
    }

    #[test]
    fn walking_reaches_vanilla_speed() {
        let mut zombie = body(64.0);
        zombie.on_ground = true;
        let start = zombie.x;
        for _ in 0..100 {
            zombie.step(Some(((1.0, 0.0), walk_accel(0.23))), false, floor_at(64));
        }
        let per_tick = zombie.velocity.0 / GROUND_FRICTION;
        // Unos 2,3 bloques por segundo, como un zombi de vanilla.
        assert!((per_tick * 20.0 - 2.33).abs() < 0.1, "{per_tick}");
        assert!(zombie.x - start > 10.0);
        assert_eq!(zombie.y, 64.0);
    }

    #[test]
    fn a_wall_blocks_and_a_jump_clears_one_block() {
        let wall = |cell: BlockCoord| cell.y < 64 || (cell.x == 2 && cell.y == 64);
        let mut zombie = body(64.0);
        zombie.on_ground = true;
        let mut blocked = false;
        for _ in 0..40 {
            blocked |= zombie
                .step(Some(((1.0, 0.0), walk_accel(0.23))), false, wall)
                .blocked;
        }
        assert!(blocked);
        assert!(zombie.x < 2.0);
        for _ in 0..40 {
            let hit = zombie
                .step(Some(((1.0, 0.0), walk_accel(0.23))), true, wall)
                .blocked;
            let _ = hit;
        }
        assert!(zombie.x > 2.0, "salta el muro de un bloque: {}", zombie.x);
    }

    #[test]
    fn a_cow_walks_down_a_staircase_instead_of_turning_back() {
        use super::super::path::{self, AIR, SOLID};

        // Cada columna +x está un bloque más baja. La vaca mide 0,9 de ancho.
        let kind = |x: i32, y: i32, _z: i32| -> u8 {
            let floor = 70 - x.max(0).min(6);
            if y < floor { SOLID } else { AIR }
        };
        let solid = |cell: BlockCoord| kind(cell.x, cell.y, cell.z) == SOLID;
        let mut cow = Body {
            x: 0.5,
            y: 70.0,
            z: 0.5,
            velocity: (0.0, 0.0, 0.0),
            on_ground: true,
            width: 0.9,
            height: 1.4,
        };
        let mut jump = false;
        let mut turned_up = 0;
        for _ in 0..120 {
            let feet = cow.y.floor() as i32;
            let origin = (cow.x.floor() as i32, feet, cow.z.floor() as i32);
            let Some((x, y, z)) = path::next_step(origin, (5, 0), 2, false, kind) else {
                break;
            };
            if x < origin.0 {
                turned_up += 1;
            }
            if y > feet {
                jump = true;
            }
            let (dx, dz) = (f64::from(x) + 0.5 - cow.x, f64::from(z) + 0.5 - cow.z);
            let len = dx.hypot(dz).max(1e-6);
            let moved = cow.step(Some(((dx / len, dz / len), walk_accel(0.2))), jump, solid);
            jump = moved.blocked && cow.on_ground;
        }
        assert_eq!(turned_up, 0, "volvió al bloque de arriba en x={}", cow.x);
        assert!(cow.y < 67.0, "no bajó la escalera: y={} x={}", cow.y, cow.x);
        assert!(cow.x > 3.0, "se quedó en el borde: x={}", cow.x);
    }
}
