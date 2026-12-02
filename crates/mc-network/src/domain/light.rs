use std::collections::VecDeque;

use super::flat_world::{MIN_Y, WORLD_HEIGHT};
use super::light_data::light_state;
use super::BlockCoord;

/// Secciones de luz de un chunk: una más por cada lado del mundo.
pub const LIGHT_SECTIONS: usize = 26;

/// Bytes de una sección de luz: 16×16×16 celdas empaquetadas a nibble.
const SECTION_BYTES: usize = 2048;

/// Bloques de los chunks vecinos que entran en el cálculo de cada chunk. La luz viaja
/// 15 bloques como mucho; con 8 la que llega desde más lejos ya vale 7 o menos, y el
/// coste es ~3 veces el de 1 bloque en vez de ~6,5 veces el de 15. Con 1 (antes) una
/// antorcha o el cielo abierto a 2 bloques del borde no iluminaban el chunk de al lado
/// y se veían costuras de luz.
pub const LIGHT_PAD: i32 = 8;
/// Rejilla con relleno: x y z de `-LIGHT_PAD` a `15 + LIGHT_PAD`.
const GRID_MIN: i32 = -LIGHT_PAD;
const GRID_MAX: i32 = 15 + LIGHT_PAD;
const GRID_WIDTH: usize = (GRID_MAX - GRID_MIN + 1) as usize;
/// La rejilla cubre las 26 secciones de luz, de `MIN_Y - 16` a `MIN_Y + WORLD_HEIGHT + 16 - 1`.
const GRID_MIN_Y: i32 = MIN_Y - 16;
const GRID_MAX_Y: i32 = MIN_Y + WORLD_HEIGHT as i32 + 16 - 1;
const GRID_HEIGHT: usize = (GRID_MAX_Y - GRID_MIN_Y + 1) as usize;
const GRID_CELLS: usize = GRID_WIDTH * GRID_HEIGHT * GRID_WIDTH;

/// Los seis vecinos de una celda.
const NEIGHBOURS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

/// Luz de un chunk: 26 secciones de luz, 2048 bytes cada una.
#[derive(Debug, Clone)]
pub struct ChunkLight {
    pub sky: Vec<[u8; SECTION_BYTES]>,
    pub block: Vec<[u8; SECTION_BYTES]>,
}

/// Luz de un chunk sin ediciones: el cielo llega a 15 sobre la altura de cada columna
/// (`heights` en orden z·16 + x) y no hay luz de bloque. El terreno no tiene voladizos
/// ni cuevas, así que no hace falta propagar. Las secciones enteras de aire van a 15 y
/// las enteras de piedra a 0 sin recorrer sus celdas.
pub fn terrain_light(heights: &[i32; 256]) -> ChunkLight {
    let lowest = heights.iter().copied().min().unwrap_or(i32::MAX);
    let highest = heights.iter().copied().max().unwrap_or(i32::MIN);
    let mut sky = Vec::with_capacity(LIGHT_SECTIONS);
    for section in 0..LIGHT_SECTIONS {
        let base_y = MIN_Y - 16 + (section as i32) * 16;
        let mut bytes = [0u8; SECTION_BYTES];
        if base_y > highest {
            bytes.fill(0xff);
        } else if base_y + 15 > lowest {
            for (column, top) in heights.iter().enumerate() {
                let (x, z) = (column % 16, column / 16);
                for y_local in 0..16usize {
                    if base_y + y_local as i32 > *top {
                        set_nibble(&mut bytes, (y_local << 8) | (z << 4) | x, 15);
                    }
                }
            }
        }
        sky.push(bytes);
    }
    ChunkLight {
        sky,
        block: vec![[0x00; SECTION_BYTES]; LIGHT_SECTIONS],
    }
}

/// Luz de cielo de un chunk sin ediciones, bajando por cada columna. Las hojas
/// restan un nivel y el pasto no resta; por debajo de la piedra profunda queda a oscuras.
pub fn shaded_columns(
    chunk_x: i32,
    chunk_z: i32,
    sky_tops: &[i32; 256],
    mut state_at: impl FnMut(BlockCoord) -> i32,
) -> ChunkLight {
    let highest = sky_tops.iter().copied().max().unwrap_or(i32::MIN);
    let low = super::terrain::DEEP_STONE_TOP + 1;
    let high = highest.max(low);
    let span = (high - low + 1) as usize;
    let mut level = [15u8; 256];
    let mut lit = vec![15u8; span * 256];
    for y in (low..=high).rev() {
        let row = (y - low) as usize * 256;
        for column in 0..256 {
            let x = chunk_x * 16 + (column % 16) as i32;
            let z = chunk_z * 16 + (column / 16) as i32;
            // La misma opacidad que el cálculo completo: el hielo deja pasar el cielo
            // y el cactus no tapa. `foliage::opacity` trata ambos como opacos.
            let damp = state_light(state_at(BlockCoord::new(x, y, z))).1;
            level[column] = level[column].saturating_sub(damp);
            lit[row + column] = level[column];
        }
    }
    let mut sky = Vec::with_capacity(LIGHT_SECTIONS);
    for section in 0..LIGHT_SECTIONS {
        let base_y = MIN_Y - 16 + (section as i32) * 16;
        let mut bytes = [0u8; SECTION_BYTES];
        if base_y > highest {
            bytes.fill(0xff);
        } else if base_y + 15 >= low {
            for column in 0..256 {
                let (x, z) = (column % 16, column / 16);
                for y_local in 0..16usize {
                    let y = base_y + y_local as i32;
                    let value = if y > highest {
                        15
                    } else if y < low {
                        0
                    } else {
                        lit[(y - low) as usize * 256 + column]
                    };
                    set_nibble(&mut bytes, (y_local << 8) | (z << 4) | x, value);
                }
            }
        }
        sky.push(bytes);
    }
    ChunkLight {
        sky,
        block: vec![[0x00; SECTION_BYTES]; LIGHT_SECTIONS],
    }
}

/// Altura de la columna que pide `compute_columns`: de `MIN_Y - 16` a la cima + 16.
pub const COLUMN_HEIGHT: usize = GRID_HEIGHT;
/// `y` de la primera celda de la columna.
pub const COLUMN_MIN_Y: i32 = GRID_MIN_Y;

/// Calcula la luz de cielo y de bloque de un chunk. `state_at` devuelve el
/// estado de cualquier bloque, incluidos los vecinos fuera del chunk.
pub fn compute(chunk_x: i32, chunk_z: i32, state_at: impl Fn(BlockCoord) -> i32) -> ChunkLight {
    compute_columns(|x, z, column| {
        for (offset, cell) in column.iter_mut().enumerate() {
            let y = GRID_MIN_Y + offset as i32;
            *cell = state_at(BlockCoord::new(chunk_x * 16 + x, y, chunk_z * 16 + z));
        }
    })
}

/// Como `compute`, pero pidiendo los bloques por columnas: `fill(x, z, columna)` con
/// x y z relativas al chunk (de `-LIGHT_PAD` a `15 + LIGHT_PAD`) rellena los estados
/// de `COLUMN_MIN_Y` hacia arriba. Así el mundo copia una columna de su array en vez
/// de buscar celda a celda en dos `HashMap` (cientos de miles de búsquedas por chunk).
///
/// Es la luz completa de vanilla: el cielo baja por las columnas y luego se propaga
/// en las seis direcciones, así que bajo un árbol, un saliente o la boca de una cueva
/// llega luz de lado en vez de quedar a 0 (negro).
pub fn compute_columns(fill: impl Fn(i32, i32, &mut [i32])) -> ChunkLight {
    let mut damp = vec![0u8; GRID_CELLS];
    let mut emit = vec![0u8; GRID_CELLS];
    let mut column = vec![0i32; GRID_HEIGHT];
    for x in GRID_MIN..=GRID_MAX {
        for z in GRID_MIN..=GRID_MAX {
            fill(x, z, &mut column);
            for (offset, state) in column.iter().enumerate() {
                let (emission, dampening) = state_light(*state);
                let index = grid_index(x, GRID_MIN_Y + offset as i32, z);
                damp[index] = dampening;
                emit[index] = emission;
            }
        }
    }

    // Luz de cielo: bajada vertical desde arriba, frenando con la opacidad.
    let mut sky = vec![0u8; GRID_CELLS];
    for x in GRID_MIN..=GRID_MAX {
        for z in GRID_MIN..=GRID_MAX {
            let mut level = 15u8;
            let mut y = GRID_MAX_Y;
            while y >= GRID_MIN_Y {
                let index = grid_index(x, y, z);
                level = level.saturating_sub(damp[index]);
                sky[index] = level;
                y -= 1;
            }
        }
    }
    // Sólo se encolan las celdas pegadas a una más oscura: son las únicas que
    // pueden mejorar a un vecino. Así el aire uniforme no llena la cola.
    let mut queue = VecDeque::new();
    for x in GRID_MIN..=GRID_MAX {
        for z in GRID_MIN..=GRID_MAX {
            for y in GRID_MIN_Y..=GRID_MAX_Y {
                let index = grid_index(x, y, z);
                let level = sky[index];
                if level < 2 {
                    continue;
                }
                let touches_darker = NEIGHBOURS.iter().any(|&(dx, dy, dz)| {
                    neighbour_index(x, y, z, dx, dy, dz).is_some_and(|n| sky[n] + 1 < level)
                });
                if touches_darker {
                    queue.push_back(index);
                }
            }
        }
    }
    propagate(&mut sky, &damp, &mut queue);

    // Luz de bloque: una fuente por cada bloque que emite.
    let mut block = vec![0u8; GRID_CELLS];
    let mut queue = VecDeque::new();
    for index in 0..GRID_CELLS {
        if emit[index] > 0 {
            block[index] = emit[index];
            queue.push_back(index);
        }
    }
    propagate(&mut block, &damp, &mut queue);

    extract(&sky, &block)
}

/// Luz de cielo de una celda del chunk (x,z en 0..16, y absoluta). Para tests.
pub fn sky_at(light: &ChunkLight, x: usize, y: i32, z: usize) -> u8 {
    cell(&light.sky, x, y, z)
}

/// Luz de bloque de una celda del chunk. Para tests.
pub fn block_at(light: &ChunkLight, x: usize, y: i32, z: usize) -> u8 {
    cell(&light.block, x, y, z)
}

/// Emisión y opacidad de un estado, con atajos para el aire y la piedra.
#[inline]
pub fn state_light(state: i32) -> (u8, u8) {
    if let Some(light) = super::foliage::light_override(state) {
        return light;
    }
    match state {
        0 => (0, 0),
        1 => (0, 15),
        _ => light_state(state),
    }
}

/// Índice de una celda dentro de la rejilla con relleno.
fn grid_index(x: i32, y: i32, z: i32) -> usize {
    let gx = (x - GRID_MIN) as usize;
    let gy = (y - GRID_MIN_Y) as usize;
    let gz = (z - GRID_MIN) as usize;
    (gy * GRID_WIDTH + gx) * GRID_WIDTH + gz
}

/// Índice del vecino si cae dentro de la rejilla.
fn neighbour_index(x: i32, y: i32, z: i32, dx: i32, dy: i32, dz: i32) -> Option<usize> {
    let nx = x + dx;
    let ny = y + dy;
    let nz = z + dz;
    if !(GRID_MIN..=GRID_MAX).contains(&nx) || !(GRID_MIN..=GRID_MAX).contains(&nz) {
        return None;
    }
    if !(GRID_MIN_Y..=GRID_MAX_Y).contains(&ny) {
        return None;
    }
    Some(grid_index(nx, ny, nz))
}

/// Propaga la luz en las seis direcciones. Un vecino recibe `nivel - max(1, opacidad)`
/// y solo se encola si mejora.
fn propagate(light: &mut [u8], damp: &[u8], queue: &mut VecDeque<usize>) {
    while let Some(index) = queue.pop_front() {
        let level = light[index];
        if level < 2 {
            continue;
        }
        let gz = index % GRID_WIDTH;
        let gx = (index / GRID_WIDTH) % GRID_WIDTH;
        let gy = index / (GRID_WIDTH * GRID_WIDTH);
        let x = gx as i32 + GRID_MIN;
        let y = gy as i32 + GRID_MIN_Y;
        let z = gz as i32 + GRID_MIN;
        for &(dx, dy, dz) in &NEIGHBOURS {
            let Some(neighbour) = neighbour_index(x, y, z, dx, dy, dz) else {
                continue;
            };
            let next = level.saturating_sub(damp[neighbour].max(1));
            if next > light[neighbour] {
                light[neighbour] = next;
                queue.push_back(neighbour);
            }
        }
    }
}

/// Empaqueta las 16×16 celdas del chunk en las 26 secciones de luz.
fn extract(sky: &[u8], block: &[u8]) -> ChunkLight {
    let mut sky_sections = Vec::with_capacity(LIGHT_SECTIONS);
    let mut block_sections = Vec::with_capacity(LIGHT_SECTIONS);
    for section in 0..LIGHT_SECTIONS {
        let base_y = MIN_Y - 16 + (section as i32) * 16;
        let mut sky_bytes = [0u8; SECTION_BYTES];
        let mut block_bytes = [0u8; SECTION_BYTES];
        for x in 0..16usize {
            for z in 0..16usize {
                for y_local in 0..16usize {
                    let y = base_y + y_local as i32;
                    let packed = (y_local << 8) | (z << 4) | x;
                    let index = grid_index(x as i32, y, z as i32);
                    set_nibble(&mut sky_bytes, packed, sky[index]);
                    set_nibble(&mut block_bytes, packed, block[index]);
                }
            }
        }
        sky_sections.push(sky_bytes);
        block_sections.push(block_bytes);
    }
    ChunkLight {
        sky: sky_sections,
        block: block_sections,
    }
}

/// Escribe un nibble en el empaquetado de vanilla: el índice par usa el nibble bajo.
fn set_nibble(bytes: &mut [u8; SECTION_BYTES], index: usize, value: u8) {
    let byte = &mut bytes[index >> 1];
    if index & 1 == 0 {
        *byte = (*byte & 0xF0) | (value & 0x0F);
    } else {
        *byte = (*byte & 0x0F) | ((value & 0x0F) << 4);
    }
}

/// Lee un nibble del empaquetado de vanilla.
fn get_nibble(bytes: &[u8; SECTION_BYTES], index: usize) -> u8 {
    (bytes[index >> 1] >> (4 * (index & 1))) & 0x0F
}

/// Lee una celda del chunk desde las secciones. Fuera del chunk devuelve 0.
fn cell(sections: &[[u8; SECTION_BYTES]], x: usize, y: i32, z: usize) -> u8 {
    if x >= 16 || z >= 16 {
        return 0;
    }
    let relative = y - (MIN_Y - 16);
    if relative < 0 {
        return 0;
    }
    let section = (relative / 16) as usize;
    if section >= LIGHT_SECTIONS {
        return 0;
    }
    let y_local = (relative % 16) as usize;
    let index = (y_local << 8) | (z << 4) | x;
    get_nibble(&sections[section], index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const STONE: i32 = 1;
    const GLASS: i32 = 661;
    const TORCH: i32 = 4926;
    const GLOWSTONE: i32 = 8686;

    fn light_of(map: &HashMap<BlockCoord, i32>) -> ChunkLight {
        compute(0, 0, |p| *map.get(&p).unwrap_or(&0))
    }

    #[test]
    fn a_flat_floor_leaves_the_sky_lit_above_and_dark_below() {
        let mut map = HashMap::new();
        for x in -1..=16 {
            for z in -1..=16 {
                for y in MIN_Y..=63 {
                    map.insert(BlockCoord::new(x, y, z), STONE);
                }
            }
        }
        let light = light_of(&map);
        assert_eq!(sky_at(&light, 8, 64, 8), 15);
        assert_eq!(sky_at(&light, 8, 100, 8), 15);
        assert_eq!(sky_at(&light, 8, 300, 8), 15);
        assert_eq!(sky_at(&light, 8, 0, 8), 0);
        assert_eq!(sky_at(&light, 8, MIN_Y, 8), 0);
        for y in [0, 64, 100, 300] {
            assert_eq!(block_at(&light, 8, y, 8), 0);
        }
    }

    #[test]
    fn a_torch_lights_the_air_around_it() {
        let mut map = HashMap::new();
        map.insert(BlockCoord::new(8, 64, 8), TORCH);
        let light = light_of(&map);
        assert_eq!(block_at(&light, 8, 64, 8), 14);
        assert_eq!(block_at(&light, 9, 64, 8), 13);
        assert_eq!(block_at(&light, 10, 64, 8), 12);
        // A 14 bloques la luz ya se agota; más lejos, oscuro.
        assert_eq!(block_at(&light, 8, 64, 8 + 14), 0);
        assert_eq!(block_at(&light, 15, 64, 15), 0);
        assert_eq!(block_at(&light, 0, 64, 0), 0);
    }

    #[test]
    fn glass_lets_the_sky_through() {
        let mut map = HashMap::new();
        for x in -1..=16 {
            for z in -1..=16 {
                map.insert(BlockCoord::new(x, 70, z), GLASS);
            }
        }
        let light = light_of(&map);
        assert_eq!(sky_at(&light, 8, 69, 8), 15);
        assert_eq!(sky_at(&light, 8, 60, 8), 15);
    }

    #[test]
    fn a_roof_shadows_the_inside() {
        // El techo cubre toda la rejilla, vecinos incluidos: no entra luz de lado.
        let mut map = HashMap::new();
        for x in -LIGHT_PAD..=15 + LIGHT_PAD {
            for z in -LIGHT_PAD..=15 + LIGHT_PAD {
                map.insert(BlockCoord::new(x, 70, z), STONE);
            }
        }
        let light = light_of(&map);
        assert_eq!(sky_at(&light, 8, 65, 8), 0);
        assert_eq!(sky_at(&light, 8, 69, 8), 0);
        assert_eq!(sky_at(&light, 8, 71, 8), 15);
    }

    #[test]
    fn light_reaches_under_a_small_overhang_from_the_side() {
        // Un tejado de 5×5: debajo ya no es negro, la luz entra por los lados como en
        // vanilla (antes la luz del cielo solo bajaba en vertical y quedaba a 0).
        let mut map = HashMap::new();
        for x in 6..=10 {
            for z in 6..=10 {
                map.insert(BlockCoord::new(x, 70, z), STONE);
            }
        }
        let light = light_of(&map);
        assert!(sky_at(&light, 8, 69, 8) >= 12, "bajo el centro del tejado");
        assert_eq!(sky_at(&light, 8, 71, 8), 15);
    }

    #[test]
    fn a_torch_in_the_next_chunk_lights_across_the_border() {
        // Antorcha a 3 bloques del borde, en el chunk vecino: su luz cruza.
        let mut map = HashMap::new();
        map.insert(BlockCoord::new(-3, 64, 8), GLOWSTONE);
        let light = light_of(&map);
        assert_eq!(block_at(&light, 0, 64, 8), 12);
    }

    #[test]
    fn glowstone_emits_fifteen() {
        let mut map = HashMap::new();
        map.insert(BlockCoord::new(4, 64, 4), GLOWSTONE);
        let light = light_of(&map);
        assert_eq!(block_at(&light, 4, 64, 4), 15);
        assert_eq!(block_at(&light, 5, 64, 4), 14);
    }

    #[test]
    fn ice_does_not_black_out_the_water_under_it() {
        const ICE: i32 = 8597;
        const WATER: i32 = 89;
        let mut tops = [55; 256];
        tops[8 * 16 + 8] = 63;
        let light = shaded_columns(0, 0, &tops, |position| {
            if position.x == 8 && position.z == 8 {
                if position.y == 63 {
                    return ICE;
                }
                if (56..63).contains(&position.y) {
                    return WATER;
                }
                if position.y <= 55 {
                    return STONE;
                }
            }
            if position.y <= 55 {
                STONE
            } else {
                0
            }
        });
        let under = sky_at(&light, 8, 62, 8);
        assert!(under >= 10, "bajo el hielo quedó a oscuras: {under}");
    }

    #[test]
    fn the_terrain_light_has_sky_only_above_each_column() {
        // Todas las columnas con superficie en y=70: el cielo empieza en 71.
        let light = terrain_light(&[70; 256]);
        // La sección 1 (y -64..-49) está bajo tierra: sin cielo.
        assert!(light.sky[1].iter().all(|byte| *byte == 0));
        // La sección 9 (y 64..79): la mitad de arriba es cielo a 15 y la de abajo no.
        assert_eq!(sky_at(&light, 3, 71, 3), 15);
        assert_eq!(sky_at(&light, 3, 70, 3), 0);
        assert!(light
            .block
            .iter()
            .all(|section| section.iter().all(|b| *b == 0)));
    }

    #[test]
    fn the_sections_are_all_the_right_size() {
        let light = light_of(&HashMap::new());
        assert_eq!(light.sky.len(), LIGHT_SECTIONS);
        assert_eq!(light.block.len(), LIGHT_SECTIONS);
        assert_eq!(light.sky.len(), 26);
        assert_eq!(light.block.len(), 26);
    }
}
