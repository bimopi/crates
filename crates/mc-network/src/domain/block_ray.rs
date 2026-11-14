use super::BlockCoord;

/// Paso del rayo en bloques: lo bastante fino para no saltarse las esquinas.
const STEP: f64 = 0.02;

/// Casilla que para un rayo, y la última casilla libre por la que pasó antes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RayHit {
    pub hit: BlockCoord,
    pub before: Option<BlockCoord>,
}

/// Lanza un rayo desde `eye` con la mirada `yaw`/`pitch` (grados, como en el protocolo)
/// y devuelve la primera casilla cuyo estado cumple `stops`, dentro de `reach` bloques.
pub fn trace(
    eye: (f64, f64, f64),
    yaw: f32,
    pitch: f32,
    reach: f64,
    stops: impl Fn(i32) -> bool,
    state_at: impl Fn(BlockCoord) -> i32,
) -> Option<RayHit> {
    let yaw = f64::from(yaw).to_radians();
    let pitch = f64::from(pitch).to_radians();
    let direction = (
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    );
    let steps = (reach / STEP).ceil() as u32;
    let mut previous: Option<BlockCoord> = None;
    for step in 0..=steps {
        let distance = f64::from(step) * STEP;
        let cell = BlockCoord::new(
            (eye.0 + direction.0 * distance).floor() as i32,
            (eye.1 + direction.1 * distance).floor() as i32,
            (eye.2 + direction.2 * distance).floor() as i32,
        );
        if previous == Some(cell) {
            continue;
        }
        if stops(state_at(cell)) {
            return Some(RayHit {
                hit: cell,
                before: previous,
            });
        }
        previous = Some(cell);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOLID: i32 = 1;
    const AIR: i32 = 0;

    #[test]
    fn looking_down_hits_the_floor_and_names_the_cell_above_it() {
        // Ojos a 70; suelo sólido en y = 68.
        let hit = trace(
            (0.5, 70.0, 0.5),
            0.0,
            90.0,
            4.5,
            |state| state == SOLID,
            |cell| if cell.y <= 68 { SOLID } else { AIR },
        )
        .unwrap();
        assert_eq!(hit.hit, BlockCoord::new(0, 68, 0));
        assert_eq!(hit.before, Some(BlockCoord::new(0, 69, 0)));
    }

    #[test]
    fn a_block_beyond_the_reach_is_not_hit() {
        // El suelo está a 6 bloques bajo los ojos y el alcance es 4.5.
        let hit = trace(
            (0.5, 70.0, 0.5),
            0.0,
            90.0,
            4.5,
            |state| state == SOLID,
            |cell| if cell.y <= 64 { SOLID } else { AIR },
        );
        assert_eq!(hit, None);
    }

    #[test]
    fn yaw_zero_looks_towards_positive_z() {
        let hit = trace(
            (0.5, 64.5, 0.5),
            0.0,
            0.0,
            4.5,
            |state| state == SOLID,
            |cell| if cell.z == 3 { SOLID } else { AIR },
        )
        .unwrap();
        assert_eq!(hit.hit, BlockCoord::new(0, 64, 3));
        assert_eq!(hit.before, Some(BlockCoord::new(0, 64, 2)));
    }
}
