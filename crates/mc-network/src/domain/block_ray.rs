use super::BlockCoord;

/// Casilla que para un rayo, y la casilla vecina por la cara en la que entró.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RayHit {
    pub hit: BlockCoord,
    pub before: Option<BlockCoord>,
}

/// Lanza un rayo desde `eye` con la mirada `yaw`/`pitch` (grados, como en el protocolo)
/// y devuelve la primera casilla cuyo estado cumple `stops`, dentro de `reach` bloques.
///
/// Recorre casilla a casilla por las caras que cruza (Amanatides–Woo), como el
/// `BlockGetter.clip` de vanilla. Antes se muestreaba cada 0,02 bloques: cerca de una
/// arista podía saltar en diagonal, así que el servidor no siempre daba con la misma
/// casilla que el cliente y `before` (donde va el cubo lleno) podía no tocar la cara
/// pulsada: el fluido aparecía en otro sitio.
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
    let direction = [
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    ];
    let origin = [eye.0, eye.1, eye.2];
    let mut cell = [
        eye.0.floor() as i32,
        eye.1.floor() as i32,
        eye.2.floor() as i32,
    ];
    let mut step = [0i32; 3];
    // Distancia a lo largo del rayo hasta la siguiente cara en cada eje, y lo que
    // cuesta cruzar una casilla entera en ese eje.
    let mut next = [f64::INFINITY; 3];
    let mut delta = [f64::INFINITY; 3];
    for axis in 0..3 {
        let d = direction[axis];
        if d > 1e-12 {
            step[axis] = 1;
            delta[axis] = 1.0 / d;
            next[axis] = (f64::from(cell[axis]) + 1.0 - origin[axis]) / d;
        } else if d < -1e-12 {
            step[axis] = -1;
            delta[axis] = -1.0 / d;
            next[axis] = (origin[axis] - f64::from(cell[axis])) / -d;
        }
    }
    let mut previous: Option<BlockCoord> = None;
    loop {
        let here = BlockCoord::new(cell[0], cell[1], cell[2]);
        if stops(state_at(here)) {
            return Some(RayHit {
                hit: here,
                before: previous,
            });
        }
        let axis = if next[0] <= next[1] && next[0] <= next[2] {
            0
        } else if next[1] <= next[2] {
            1
        } else {
            2
        };
        let travelled = next[axis];
        if travelled > reach || !travelled.is_finite() {
            return None;
        }
        previous = Some(here);
        cell[axis] += step[axis];
        next[axis] += delta[axis];
    }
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

    #[test]
    fn before_always_shares_a_face_with_the_hit() {
        // Mirando en diagonal a una esquina: el muestreo podía devolver una casilla
        // en diagonal; el recorrido por caras nunca.
        for yaw in (0..360).step_by(7) {
            for pitch in (-80..=80).step_by(9) {
                let hit = trace(
                    (0.3, 64.6, 0.7),
                    yaw as f32,
                    pitch as f32,
                    5.0,
                    |state| state == SOLID,
                    |cell| {
                        if cell.x.abs() >= 3 || cell.z.abs() >= 3 || cell.y <= 62 {
                            SOLID
                        } else {
                            AIR
                        }
                    },
                );
                let Some(RayHit {
                    hit,
                    before: Some(before),
                }) = hit
                else {
                    continue;
                };
                let distance =
                    (hit.x - before.x).abs() + (hit.y - before.y).abs() + (hit.z - before.z).abs();
                assert_eq!(distance, 1, "yaw {yaw} pitch {pitch}: {hit:?} {before:?}");
            }
        }
    }
}
