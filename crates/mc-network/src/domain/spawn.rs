//! Dónde puede aparecer un jugador (`PlayerSpawnFinder` de 26.3).
//!
//! Vanilla baraja las columnas del radio con un coprimo. Aquí se prueban en orden
//! fijo, la del origen primero, para que la aparición no dependa del reloj. El
//! suelo es una cara superior sólida que no sea hoja: `blocks_motion` y
//! `MOTION_BLOCKING_NO_LEAVES`. Encima hacen falta dos casillas sin sólido ni
//! fluido. Un fluido corta la columna, como `getLevelRespawnPos`.

use super::flat_world::{MIN_Y, WORLD_HEIGHT};
use super::fluid;
use super::heightmap;
use super::BlockCoord;

/// Radio por defecto de `GameRules.RESPAWN_RADIUS` cuando no se dice otro.
pub const DEFAULT_RESPAWN_RADIUS: i32 = 10;
/// Tope de `PlayerSpawnFinder.ABSOLUTE_MAX_ATTEMPTS`.
const MAX_ATTEMPTS: usize = 1024;

/// Casilla de los pies, o `None` si ninguna columna del radio vale.
pub fn find_spawn(
    get: &impl Fn(BlockCoord) -> i32,
    origin: (i32, i32),
    radius: i32,
) -> Option<BlockCoord> {
    let radius = radius.max(0);
    let mut tried = 0usize;
    for band in 0..=radius {
        for dz in -band..=band {
            for dx in -band..=band {
                if dx.abs() != band && dz.abs() != band {
                    continue;
                }
                if tried >= MAX_ATTEMPTS {
                    return None;
                }
                tried += 1;
                if let Some(feet) = column_spawn(get, origin.0 + dx, origin.1 + dz) {
                    return Some(feet);
                }
            }
        }
    }
    None
}

/// `getLevelRespawnPos` de una sola columna. Devuelve la casilla de aire de los pies.
pub fn column_spawn(get: &impl Fn(BlockCoord) -> i32, x: i32, z: i32) -> Option<BlockCoord> {
    let max_y = MIN_Y + WORLD_HEIGHT as i32 - 1;
    let mut top = MIN_Y;
    for y in (MIN_Y..=max_y).rev() {
        let state = get(BlockCoord::new(x, y, z));
        if !heightmap::is_air(state) {
            top = y;
            break;
        }
    }
    if top <= MIN_Y && heightmap::is_air(get(BlockCoord::new(x, MIN_Y, z))) {
        return None;
    }
    for y in (MIN_Y..=top).rev() {
        let state = get(BlockCoord::new(x, y, z));
        if fluid::is_fluid(state) {
            return None;
        }
        if is_stand_floor(state) {
            let feet = BlockCoord::new(x, y + 1, z);
            let head = BlockCoord::new(x, y + 2, z);
            if feet.y < max_y && is_free(get(feet)) && is_free(get(head)) {
                return Some(feet);
            }
            return None;
        }
    }
    None
}

/// Cara de arriba donde se puede estar de pie: sólido de verdad, no una hoja.
fn is_stand_floor(state: i32) -> bool {
    heightmap::blocks_motion(state) && heightmap::is_motion_blocking_no_leaves(state)
}

fn is_free(state: i32) -> bool {
    !heightmap::blocks_motion(state) && !fluid::is_fluid(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::flat_world::{BLOCK_STATE_AIR, BLOCK_STATE_STONE, FLOOR_TOP_Y};

    /// `oak_leaves` del mapa de altura: entra en `MOTION_BLOCKING` y no en el suelo.
    const OAK_LEAVES: i32 = 294;

    fn flat_with_canopy(position: BlockCoord) -> i32 {
        if position.y == 80 {
            OAK_LEAVES
        } else if (MIN_Y..=FLOOR_TOP_Y).contains(&position.y) {
            BLOCK_STATE_STONE
        } else {
            BLOCK_STATE_AIR
        }
    }

    #[test]
    fn la_copa_no_es_el_suelo() {
        let feet = column_spawn(&flat_with_canopy, 0, 0).expect("hay suelo");
        assert_eq!(feet, BlockCoord::new(0, FLOOR_TOP_Y + 1, 0));
        assert!(
            !heightmap::blocks_motion(OAK_LEAVES)
                || !heightmap::is_motion_blocking_no_leaves(OAK_LEAVES)
        );
    }

    #[test]
    fn el_origen_se_prueba_antes_que_el_resto_del_radio() {
        let get = |position: BlockCoord| {
            if position.x == 0 && position.z == 0 {
                BLOCK_STATE_AIR
            } else if (MIN_Y..=FLOOR_TOP_Y).contains(&position.y) {
                BLOCK_STATE_STONE
            } else {
                BLOCK_STATE_AIR
            }
        };
        let feet = find_spawn(&get, (0, 0), 2).expect("hay una columna al lado");
        assert_ne!((feet.x, feet.z), (0, 0));
        assert_eq!(feet.x.abs().max(feet.z.abs()), 1);
    }
}
