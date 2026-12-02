use crate::domain::flat_world::{BLOCK_STATE_AIR, SECTION_COUNT};
use crate::domain::light::{ChunkLight, LIGHT_SECTIONS};

use super::error::CodecError;
use super::reader::Reader;
use super::varint;

const SECTION_CELLS: usize = 4096;
/// Celdas de bioma de una sección: 4×4×4. El bioma es el mismo en todas las alturas.
const BIOME_CELLS: usize = 64;
/// Celdas horizontales de 4×4 del chunk, en orden de filas de z.
const BIOME_COLUMNS: usize = 16;
const MIN_BLOCK_BITS: u32 = 4;
const MAX_BLOCK_BITS: u32 = 8;
const MIN_BIOME_BITS: u32 = 1;
const MAX_BIOME_BITS: u32 = 3;
/// Bits de la paleta global (`Strategy.globalPaletteBitsInMemory`): techo de log2 del
/// tamaño del registro. 26.3 tiene 35 723 estados de bloque (16 bits) y 67 biomas (7).
/// Por encima de `MAX_*_BITS` vanilla deja de usar paleta y escribe los ids tal cual.
const GLOBAL_BLOCK_BITS: u32 = 16;
const GLOBAL_BIOME_BITS: u32 = 7;
const LIGHT_SECTION_BYTES: usize = 2048;

pub fn write_chunk(
    out: &mut Vec<u8>,
    x: i32,
    z: i32,
    biomes: &[i32; BIOME_COLUMNS],
    block_states: &[i32],
    light: &ChunkLight,
) -> Result<(), CodecError> {
    out.extend_from_slice(&x.to_be_bytes());
    out.extend_from_slice(&z.to_be_bytes());
    write_chunk_body(out, biomes, block_states, light)
}

fn write_chunk_body(
    out: &mut Vec<u8>,
    biomes: &[i32; BIOME_COLUMNS],
    block_states: &[i32],
    light: &ChunkLight,
) -> Result<(), CodecError> {
    write_heightmaps(out, block_states);
    let sections = section_buffer(biomes, block_states)?;
    varint::write(out, sections.len() as i32);
    out.extend_from_slice(&sections);
    varint::write(out, 0);
    write_light(out, light);
    Ok(())
}

/// Los mapas de altura que van al cliente (`Heightmap.Types` con uso `CLIENT`), como
/// `Map<Types, long[]>`: número de entradas y, por cada una, su id y el array de `long`.
fn write_heightmaps(out: &mut Vec<u8>, block_states: &[i32]) {
    let maps = crate::domain::heightmap::client_maps(block_states);
    varint::write(out, maps.len() as i32);
    for (id, data) in maps {
        varint::write(out, id);
        varint::write(out, data.len() as i32);
        for word in data {
            out.extend_from_slice(&word.to_be_bytes());
        }
    }
}

fn section_buffer(
    biomes: &[i32; BIOME_COLUMNS],
    block_states: &[i32],
) -> Result<Vec<u8>, CodecError> {
    // Los biomas son iguales en todas las secciones: su contenedor se codifica una vez.
    let mut biome_container = Vec::new();
    write_palette(
        &mut biome_container,
        &biome_cells(biomes),
        MIN_BIOME_BITS,
        MAX_BIOME_BITS,
        GLOBAL_BIOME_BITS,
    )?;
    let mut out = Vec::new();
    // Las secciones que trae el chunk: 24 en el overworld y 16 en el Nether y el End
    // (ya recortadas a la altura de su `dimension_type`).
    let section_count = (block_states.len() / SECTION_CELLS).min(SECTION_COUNT);
    for section in 0..section_count {
        let cells = &block_states[section * SECTION_CELLS..(section + 1) * SECTION_CELLS];
        let non_air = cells
            .iter()
            .filter(|state| **state != BLOCK_STATE_AIR)
            .count() as i16;
        out.extend_from_slice(&non_air.to_be_bytes());
        out.extend_from_slice(&0i16.to_be_bytes());
        write_palette(
            &mut out,
            cells,
            MIN_BLOCK_BITS,
            MAX_BLOCK_BITS,
            GLOBAL_BLOCK_BITS,
        )?;
        out.extend_from_slice(&biome_container);
    }
    Ok(out)
}

/// Las 64 celdas de bioma de una sección: la de la fila de 4×4 se repite en cada altura.
fn biome_cells(biomes: &[i32; BIOME_COLUMNS]) -> Vec<i32> {
    (0..BIOME_CELLS)
        .map(|index| biomes[index % BIOME_COLUMNS])
        .collect()
}

/// Contenedor paletizado de vanilla: si todas las celdas son iguales va un solo valor;
/// si no, una paleta con los estados y los índices empaquetados en longs; y si la
/// paleta no cabe en `max_bits`, la paleta global (los ids directos, sin lista).
/// Antes ese último caso devolvía error y el jugador se desconectaba cada vez que se
/// acercaba a una sección con más de 256 estados o más de 8 biomas distintos.
fn write_palette(
    out: &mut Vec<u8>,
    cells: &[i32],
    min_bits: u32,
    max_bits: u32,
    global_bits: u32,
) -> Result<(), CodecError> {
    if let Some(&first) = cells.first() {
        if cells.iter().all(|state| *state == first) {
            out.push(0);
            varint::write(out, first);
            return Ok(());
        }
    }
    // Paleta en orden de aparición y el índice de cada celda, de una sola pasada. Las
    // celdas vecinas suelen repetir estado (se mira primero el último), y casi todas
    // las paletas son pequeñas: búsqueda lineal, que es más rápida que un `HashMap`.
    // Solo una paleta grande pasa a un mapa.
    let mut palette: Vec<i32> = Vec::new();
    let mut indices: Vec<u64> = Vec::with_capacity(cells.len());
    let mut map: Option<std::collections::HashMap<i32, u64>> = None;
    let mut last: Option<(i32, u64)> = None;
    for &state in cells {
        let index = match last {
            Some((seen, index)) if seen == state => index,
            _ => {
                let found = match &map {
                    Some(map) => map.get(&state).copied(),
                    None => palette.iter().position(|&s| s == state).map(|i| i as u64),
                };
                let index = found.unwrap_or_else(|| {
                    palette.push(state);
                    let index = (palette.len() - 1) as u64;
                    if let Some(map) = map.as_mut() {
                        map.insert(state, index);
                    } else if palette.len() > 32 {
                        map = Some(
                            palette
                                .iter()
                                .enumerate()
                                .map(|(i, s)| (*s, i as u64))
                                .collect(),
                        );
                    }
                    index
                });
                last = Some((state, index));
                index
            }
        };
        indices.push(index);
    }

    let mut bits = min_bits;
    while (1usize << bits) < palette.len() {
        bits += 1;
    }
    if bits > max_bits {
        if cells
            .iter()
            .any(|state| *state < 0 || (*state as u64) >> global_bits != 0)
        {
            return Err(CodecError::PaletteTooLarge(palette.len()));
        }
        out.push(global_bits as u8);
        write_packed(
            out,
            cells.iter().map(|state| *state as u64),
            cells.len(),
            global_bits,
        );
        return Ok(());
    }

    out.push(bits as u8);
    varint::write(out, palette.len() as i32);
    for state in &palette {
        varint::write(out, *state);
    }
    write_packed(out, indices.into_iter(), cells.len(), bits);
    Ok(())
}

/// Empaqueta valores de `bits` bits en longs sin partir ninguno entre dos longs
/// (`SimpleBitStorage`), sin prefijo de longitud (formato de 1.21.5+).
fn write_packed(out: &mut Vec<u8>, values: impl Iterator<Item = u64>, count: usize, bits: u32) {
    let per_long = (64 / bits) as usize;
    let mut data = vec![0u64; count.div_ceil(per_long)];
    for (index, value) in values.enumerate() {
        let shift = (index % per_long) as u32 * bits;
        data[index / per_long] |= value << shift;
    }
    for long in data {
        out.extend_from_slice(&long.to_be_bytes());
    }
}

/// Escribe la luz de un chunk: cuatro máscaras y las secciones con datos.
/// `skyYMask`, `blockYMask`, `emptySkyYMask` y `emptyBlockYMask`; después las
/// listas de arrays de 2048 bytes de las secciones que sí llevan datos.
pub(crate) fn write_light(out: &mut Vec<u8>, light: &ChunkLight) {
    let (sky_data, empty_sky) = split_sections(&light.sky);
    let (block_data, empty_block) = split_sections(&light.block);
    write_bit_set(out, &sky_data);
    write_bit_set(out, &block_data);
    write_bit_set(out, &empty_sky);
    write_bit_set(out, &empty_block);
    write_section_list(out, &light.sky, &sky_data);
    write_section_list(out, &light.block, &block_data);
}

/// Separa las secciones que tienen algún byte distinto de cero de las vacías.
fn split_sections(sections: &[[u8; LIGHT_SECTION_BYTES]]) -> (Vec<usize>, Vec<usize>) {
    let mut data = Vec::new();
    let mut empty = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if section.iter().any(|byte| *byte != 0) {
            data.push(index);
        } else {
            empty.push(index);
        }
    }
    (data, empty)
}

/// Escribe la lista de secciones con datos: cuántas, y por cada una su longitud
/// (2048) y sus bytes.
fn write_section_list(out: &mut Vec<u8>, sections: &[[u8; LIGHT_SECTION_BYTES]], data: &[usize]) {
    varint::write(out, data.len() as i32);
    for index in data {
        varint::write(out, LIGHT_SECTION_BYTES as i32);
        out.extend_from_slice(&sections[*index]);
    }
}

fn write_bit_set(out: &mut Vec<u8>, bits: &[usize]) {
    let bytes = bit_set_bytes(bits);
    varint::write(out, bytes.len() as i32);
    out.extend_from_slice(&bytes);
}

fn bit_set_bytes(bits: &[usize]) -> Vec<u8> {
    let Some(highest) = bits.iter().max() else {
        return Vec::new();
    };
    let mut bytes = vec![0u8; highest / 8 + 1];
    for bit in bits {
        bytes[bit / 8] |= 1 << (bit % 8);
    }
    bytes
}

/// Un chunk de `LevelChunkWithLight` leído de vuelta a sus piezas. El puente Bedrock lo
/// necesita: la sesión manda el chunk Java y del otro lado hay que reconstruir los estados.
pub struct DecodedChunk {
    pub x: i32,
    pub z: i32,
    /// Id de registro del bioma de cada celda de 4×4 horizontal (16 celdas).
    pub biomes: [i32; BIOME_COLUMNS],
    pub block_states: Vec<i32>,
    pub light: ChunkLight,
}

/// Deshace `write_chunk`: coordenadas, secciones paletizadas (bloques y biomas), la lista
/// de entidades de bloque (que el servidor manda siempre vacía) y la luz.
pub fn read_chunk(payload: &[u8]) -> Result<DecodedChunk, CodecError> {
    let mut reader = Reader::new(payload);
    let x = reader.read_i32()?;
    let z = reader.read_i32()?;
    read_heightmaps(&mut reader)?;
    // El servidor serializa las secciones como un bloque de bytes con su longitud delante
    // (no un recuento): se parsean secciones hasta consumir esos bytes.
    let section_bytes = reader.read_varint()?;
    let section_bytes = usize::try_from(section_bytes).map_err(|_| CodecError::FrameTooLarge(0))?;
    let mut block_states = Vec::new();
    let mut biomes = [BLOCK_STATE_AIR; BIOME_COLUMNS];
    let remaining_at_start = reader.remaining();
    while remaining_at_start - reader.remaining() < section_bytes {
        let _non_air = reader.read_i16()?;
        let _block_count = reader.read_i16()?;
        block_states.extend(read_palette(
            &mut reader,
            SECTION_CELLS,
            MAX_BLOCK_BITS,
            GLOBAL_BLOCK_BITS,
        )?);
        let cells = read_palette(&mut reader, BIOME_CELLS, MAX_BIOME_BITS, GLOBAL_BIOME_BITS)?;
        for (index, cell) in cells.iter().take(BIOME_COLUMNS).enumerate() {
            biomes[index] = *cell;
        }
    }
    skip_block_entities(&mut reader)?;
    let light = read_light(&mut reader)?;
    Ok(DecodedChunk {
        x,
        z,
        biomes,
        block_states,
        light,
    })
}

fn read_heightmaps(reader: &mut Reader<'_>) -> Result<(), CodecError> {
    let count = reader.read_varint()?;
    let count = usize::try_from(count).map_err(|_| CodecError::FrameTooLarge(0))?;
    for _ in 0..count {
        let _id = reader.read_varint()?;
        let longs = reader.read_varint()?;
        let longs = usize::try_from(longs).map_err(|_| CodecError::FrameTooLarge(0))?;
        reader.skip(longs * 8)?;
    }
    Ok(())
}

/// El servidor no manda entidades de bloque en el chunk (`write_chunk` escribe 0), pero la
/// lista podría llegar: el formato es un compuesto NBT por entidad. Se salta por longitud.
fn skip_block_entities(reader: &mut Reader<'_>) -> Result<(), CodecError> {
    let count = reader.read_varint()?;
    let count = usize::try_from(count).map_err(|_| CodecError::FrameTooLarge(0))?;
    // El servidor de este proyecto siempre manda 0; un valor distinto se rechaza en vez de
    // adivinar el NBT.
    if count != 0 {
        return Err(CodecError::UnexpectedEnd);
    }
    Ok(())
}

/// Inverso de `write_palette`: `bits` 0 = un solo valor; si `bits` no pasa del máximo, una
/// paleta con sus índices empaquetados en longs; si no, los ids globales directos.
fn read_palette(
    reader: &mut Reader<'_>,
    count: usize,
    max_bits: u32,
    global_bits: u32,
) -> Result<Vec<i32>, CodecError> {
    let bits = reader.read_u8()? as u32;
    if bits == 0 {
        let value = reader.read_varint()?;
        return Ok(vec![value; count]);
    }
    let palette = if bits <= max_bits {
        let length = reader.read_varint()?;
        let length = usize::try_from(length).map_err(|_| CodecError::FrameTooLarge(0))?;
        let mut palette = Vec::with_capacity(length);
        for _ in 0..length {
            palette.push(reader.read_varint()?);
        }
        Some(palette)
    } else {
        if bits != global_bits {
            return Err(CodecError::BadCompression);
        }
        None
    };
    let per_long = (64 / bits) as usize;
    let longs = count.div_ceil(per_long);
    let mut values = Vec::with_capacity(count);
    let mask = if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    };
    for _ in 0..longs {
        let mut word = reader.read_i64()? as u64;
        for _ in 0..per_long {
            if values.len() == count {
                break;
            }
            let index = (word & mask) as i32;
            values.push(match &palette {
                Some(palette) => *palette.get(index as usize).unwrap_or(&0),
                None => index,
            });
            word >>= bits;
        }
    }
    Ok(values)
}

/// Inverso de `write_light`: cuatro máscaras, la lista de secciones de cielo con datos y la
/// de bloques con datos; las que no están van a cero.
fn read_light(reader: &mut Reader<'_>) -> Result<ChunkLight, CodecError> {
    for _ in 0..4 {
        let length = reader.read_varint()?;
        let length = usize::try_from(length).map_err(|_| CodecError::FrameTooLarge(0))?;
        reader.skip(length)?;
    }
    let mut sky = vec![[0u8; LIGHT_SECTION_BYTES]; LIGHT_SECTIONS];
    let mut block = vec![[0u8; LIGHT_SECTION_BYTES]; LIGHT_SECTIONS];
    read_section_list(reader, &mut sky)?;
    read_section_list(reader, &mut block)?;
    Ok(ChunkLight { sky, block })
}

fn read_section_list(
    reader: &mut Reader<'_>,
    sections: &mut [[u8; LIGHT_SECTION_BYTES]],
) -> Result<(), CodecError> {
    let count = reader.read_varint()?;
    let count = usize::try_from(count).map_err(|_| CodecError::FrameTooLarge(0))?;
    for index in 0..count {
        let length = reader.read_varint()?;
        let length = usize::try_from(length).map_err(|_| CodecError::FrameTooLarge(0))?;
        if length != LIGHT_SECTION_BYTES {
            return Err(CodecError::BadCompression);
        }
        let bytes = reader.read_bytes(length)?;
        if let Some(section) = sections.get_mut(index) {
            section.copy_from_slice(bytes);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_biome_everywhere_is_a_single_value_container() {
        let mut out = Vec::new();
        write_palette(
            &mut out,
            &biome_cells(&[7; 16]),
            MIN_BIOME_BITS,
            MAX_BIOME_BITS,
            GLOBAL_BIOME_BITS,
        )
        .unwrap();
        assert_eq!(out, vec![0, 7]);
    }

    #[test]
    fn two_biomes_use_a_one_bit_palette() {
        let mut biomes = [1; 16];
        biomes[15] = 2;
        let mut out = Vec::new();
        write_palette(
            &mut out,
            &biome_cells(&biomes),
            MIN_BIOME_BITS,
            MAX_BIOME_BITS,
            GLOBAL_BIOME_BITS,
        )
        .unwrap();
        // Bits por índice, tamaño de la paleta y las dos entradas.
        assert_eq!(out[0], 1);
        assert_eq!(out[1], 2);
        assert_eq!(&out[2..4], &[1, 2]);
    }

    #[test]
    fn nine_biomes_switch_to_the_global_palette_instead_of_failing() {
        // Más de 8 biomas no caben en 3 bits.
        let mut biomes = [1; 16];
        for (index, biome) in [2, 3, 4, 5, 6, 7, 8, 66].into_iter().enumerate() {
            biomes[index] = biome;
        }
        let mut out = Vec::new();
        write_palette(
            &mut out,
            &biome_cells(&biomes),
            MIN_BIOME_BITS,
            MAX_BIOME_BITS,
            GLOBAL_BIOME_BITS,
        )
        .unwrap();
        // 7 bits, sin paleta, 64 celdas a 9 por long = 8 longs.
        assert_eq!(out[0], 7);
        assert_eq!(out.len(), 1 + 8 * 8);
        let first = u64::from_be_bytes(out[1..9].try_into().unwrap());
        assert_eq!(first & 0x7f, 2, "la celda 0 lleva el id directo");
        assert_eq!((first >> 7) & 0x7f, 3);
    }

    #[test]
    fn a_section_with_300_states_uses_16_bit_global_ids() {
        let cells: Vec<i32> = (0..4096).map(|index| index % 300 + 1).collect();
        let mut out = Vec::new();
        write_palette(
            &mut out,
            &cells,
            MIN_BLOCK_BITS,
            MAX_BLOCK_BITS,
            GLOBAL_BLOCK_BITS,
        )
        .unwrap();
        assert_eq!(out[0], 16);
        // 4096 celdas a 4 por long.
        assert_eq!(out.len(), 1 + 1024 * 8);
        let first = u64::from_be_bytes(out[1..9].try_into().unwrap());
        assert_eq!(first & 0xffff, 1);
        assert_eq!((first >> 16) & 0xffff, 2);
    }
}
