//! Mapas de altura de un chunk, los que vanilla manda al cliente en el paquete de chunk.
//!
//! Port de `net.minecraft.world.level.levelgen.Heightmap`: para cada columna, la `y`
//! del bloque más alto que cumple el predicado del tipo, más uno (o `min_y` si no hay
//! ninguno). Se guardan en un `SimpleBitStorage` de `ceil(log2(altura + 1))` bits por
//! valor y el valor es relativo a `min_y`.
//!
//! Solo se calculan los tipos con `Usage.CLIENT`: `WORLD_SURFACE` (no aire),
//! `MOTION_BLOCKING` (bloquea el movimiento o tiene fluido) y
//! `MOTION_BLOCKING_NO_LEAVES` (lo mismo sin hojas). El cliente los usa para la lluvia,
//! la nieve y el sombreado; sin ellos llovía dentro de las cuevas.

use std::sync::OnceLock;

use super::flat_world::{MIN_Y, WORLD_HEIGHT};

#[path = "tables/motion_states.rs"]
mod motion_states;

/// Ids de `Heightmap.Types` (el orden del `EnumMap` es el de estos ids).
pub const WORLD_SURFACE_ID: i32 = 1;
pub const MOTION_BLOCKING_ID: i32 = 4;
pub const MOTION_BLOCKING_NO_LEAVES_ID: i32 = 5;

/// Estados de aire de 26.3: `air`, `void_air` y `cave_air`.
const AIR_STATES: [i32; 3] = [0, 18_649, 18_650];

/// Los tres mapas de un chunk, por columna `z·16 + x`, con la altura absoluta (y + 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heightmaps {
    pub world_surface: [i32; 256],
    pub motion_blocking: [i32; 256],
    pub motion_blocking_no_leaves: [i32; 256],
}

/// Tabla de bits por estado: bit 0 bloquea el movimiento (con fluidos), bit 1 lo mismo
/// sin hojas, bit 2 bloquea el movimiento (sin contar fluidos).
fn classes() -> &'static [u8] {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let max = motion_states::MOTION_BLOCKING
            .iter()
            .chain(motion_states::MOTION_BLOCKING_NO_LEAVES)
            .chain(motion_states::BLOCKS_MOTION)
            .map(|&(_, last)| usize::from(last))
            .max()
            .unwrap_or(0);
        let mut table = vec![0u8; max + 1];
        for (bit, spans) in [
            motion_states::MOTION_BLOCKING,
            motion_states::MOTION_BLOCKING_NO_LEAVES,
            motion_states::BLOCKS_MOTION,
        ]
        .iter()
        .enumerate()
        {
            for &(first, last) in spans.iter() {
                for state in first..=last {
                    table[usize::from(state)] |= 1 << bit;
                }
            }
        }
        table
    })
}

fn class(state: i32) -> u8 {
    usize::try_from(state)
        .ok()
        .and_then(|index| classes().get(index).copied())
        .unwrap_or(0)
}

/// `MOTION_BLOCKING`: el bloque está en `blocks_motion_in_heightmap` o tiene fluido.
pub fn is_motion_blocking(state: i32) -> bool {
    class(state) & 1 != 0
}

/// `MOTION_BLOCKING_NO_LEAVES`.
pub fn is_motion_blocking_no_leaves(state: i32) -> bool {
    class(state) & 2 != 0
}

/// El bloque está en el tag `blocks_motion` (sólido para el movimiento, sin fluidos).
/// Es el predicado de `OCEAN_FLOOR`.
pub fn blocks_motion(state: i32) -> bool {
    class(state) & 4 != 0
}

/// ¿Es aire (cualquiera de los tres)?
pub fn is_air(state: i32) -> bool {
    AIR_STATES.contains(&state)
}

/// Calcula los tres mapas de un chunk. `block_states` va en el orden del paquete
/// (`y_local·256 + z·16 + x`, con `y_local = y - MIN_Y`).
pub fn compute(block_states: &[i32]) -> Heightmaps {
    let mut maps = Heightmaps {
        world_surface: [MIN_Y; 256],
        motion_blocking: [MIN_Y; 256],
        motion_blocking_no_leaves: [MIN_Y; 256],
    };
    let height = (block_states.len() / 256).min(WORLD_HEIGHT);
    for column in 0..256 {
        let (mut surface, mut blocking, mut no_leaves) = (false, false, false);
        for local_y in (0..height).rev() {
            let state = block_states[local_y * 256 + column];
            let y = MIN_Y + local_y as i32 + 1;
            if !surface && !is_air(state) {
                maps.world_surface[column] = y;
                surface = true;
            }
            let bits = class(state);
            if !blocking && bits & 1 != 0 {
                maps.motion_blocking[column] = y;
                blocking = true;
            }
            if !no_leaves && bits & 2 != 0 {
                maps.motion_blocking_no_leaves[column] = y;
                no_leaves = true;
            }
            if surface && blocking && no_leaves {
                break;
            }
        }
    }
    maps
}

/// Bits por valor de un mapa: `Mth.ceillog2(altura + 1)`.
fn bits_for(world_height: usize) -> u32 {
    usize::BITS - world_height.leading_zeros()
}

/// Empaqueta 256 alturas como `SimpleBitStorage` (los valores no cruzan de un `long` a
/// otro). Es `Heightmap.getRawData`.
pub fn pack(heights: &[i32; 256], min_y: i32, world_height: usize) -> Vec<i64> {
    let bits = bits_for(world_height);
    let per_long = (64 / bits) as usize;
    let mut out = vec![0i64; 256usize.div_ceil(per_long)];
    let mask = (1u64 << bits) - 1;
    for (index, &height) in heights.iter().enumerate() {
        let value = ((height - min_y).max(0) as u64) & mask;
        let shift = (index % per_long) as u32 * bits;
        out[index / per_long] |= (value << shift) as i64;
    }
    out
}

/// Los mapas que van al cliente en el orden de su `EnumMap`: `(id, datos)`.
pub fn client_maps(block_states: &[i32]) -> [(i32, Vec<i64>); 3] {
    let maps = compute(block_states);
    [
        (
            WORLD_SURFACE_ID,
            pack(&maps.world_surface, MIN_Y, WORLD_HEIGHT),
        ),
        (
            MOTION_BLOCKING_ID,
            pack(&maps.motion_blocking, MIN_Y, WORLD_HEIGHT),
        ),
        (
            MOTION_BLOCKING_NO_LEAVES_ID,
            pack(&maps.motion_blocking_no_leaves, MIN_Y, WORLD_HEIGHT),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::flat_world::{BLOCK_STATE_STONE, SECTION_COUNT};

    const OAK_LEAVES: i32 = 294;
    const WATER: i32 = crate::domain::fluid::WATER;

    #[test]
    fn la_piedra_bloquea_y_el_aire_no() {
        assert!(is_motion_blocking(BLOCK_STATE_STONE));
        assert!(!is_motion_blocking(0));
        assert!(is_motion_blocking(WATER), "el agua tiene fluido");
        assert!(!blocks_motion(WATER));
        assert!(is_motion_blocking(OAK_LEAVES));
        assert!(!is_motion_blocking_no_leaves(OAK_LEAVES));
    }

    #[test]
    fn calcula_las_tres_alturas_de_una_columna() {
        let mut states = vec![0; SECTION_COUNT * 4096];
        let at = |y: i32| (y - MIN_Y) as usize * 256;
        for y in MIN_Y..=60 {
            states[at(y)] = BLOCK_STATE_STONE;
        }
        states[at(61)] = WATER;
        states[at(70)] = OAK_LEAVES;
        let maps = compute(&states);
        assert_eq!(maps.world_surface[0], 71);
        assert_eq!(maps.motion_blocking[0], 71);
        assert_eq!(maps.motion_blocking_no_leaves[0], 62);
        // Una columna vacía queda en el mínimo.
        assert_eq!(maps.world_surface[1], MIN_Y);
    }

    #[test]
    fn empaqueta_como_simple_bit_storage() {
        // 384 de alto: 9 bits, 7 valores por long, 37 longs.
        let mut heights = [MIN_Y; 256];
        heights[0] = MIN_Y + 5;
        heights[1] = MIN_Y + 1;
        heights[7] = MIN_Y + 384;
        let packed = pack(&heights, MIN_Y, 384);
        assert_eq!(packed.len(), 37);
        assert_eq!(packed[0], 5 | (1 << 9));
        assert_eq!(packed[1], 384);
    }
}
