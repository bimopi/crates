use crate::domain::flat_world::{BLOCK_STATE_AIR, SECTION_COUNT};
use crate::domain::light::ChunkLight;

use super::error::CodecError;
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
    varint::write(out, 0);
    let sections = section_buffer(biomes, block_states)?;
    varint::write(out, sections.len() as i32);
    out.extend_from_slice(&sections);
    varint::write(out, 0);
    write_light(out, light);
    Ok(())
}

fn section_buffer(biomes: &[i32; BIOME_COLUMNS], block_states: &[i32]) -> Result<Vec<u8>, CodecError> {
    // Los biomas son iguales en todas las secciones: su contenedor se codifica una vez.
    let mut biome_container = Vec::new();
    write_palette(&mut biome_container, &biome_cells(biomes), MIN_BIOME_BITS, MAX_BIOME_BITS)?;
    let mut out = Vec::new();
    for section in 0..SECTION_COUNT {
        let cells = &block_states[section * SECTION_CELLS..(section + 1) * SECTION_CELLS];
        let non_air = cells
            .iter()
            .filter(|state| **state != BLOCK_STATE_AIR)
            .count() as i16;
        out.extend_from_slice(&non_air.to_be_bytes());
        out.extend_from_slice(&0i16.to_be_bytes());
        write_palette(&mut out, cells, MIN_BLOCK_BITS, MAX_BLOCK_BITS)?;
        out.extend_from_slice(&biome_container);
    }
    Ok(out)
}

/// Las 64 celdas de bioma de una sección: la de la fila de 4×4 se repite en cada altura.
fn biome_cells(biomes: &[i32; BIOME_COLUMNS]) -> Vec<i32> {
    (0..BIOME_CELLS).map(|index| biomes[index % BIOME_COLUMNS]).collect()
}

/// Contenedor paletizado de vanilla: si todas las celdas son iguales va un solo valor;
/// si no, una paleta con los estados y los índices empaquetados en longs.
fn write_palette(
    out: &mut Vec<u8>,
    cells: &[i32],
    min_bits: u32,
    max_bits: u32,
) -> Result<(), CodecError> {
    if let Some(&first) = cells.first() {
        if cells.iter().all(|state| *state == first) {
            out.push(0);
            varint::write(out, first);
            return Ok(());
        }
    }
    let mut palette: Vec<i32> = Vec::new();
    for state in cells {
        if !palette.contains(state) {
            palette.push(*state);
        }
    }

    let mut bits = min_bits;
    while (1usize << bits) < palette.len() {
        bits += 1;
    }
    if bits > max_bits {
        return Err(CodecError::PaletteTooLarge(palette.len()));
    }

    out.push(bits as u8);
    varint::write(out, palette.len() as i32);
    for state in &palette {
        varint::write(out, *state);
    }

    let per_long = (64 / bits) as usize;
    let mut data = vec![0u64; cells.len().div_ceil(per_long)];
    for (index, state) in cells.iter().enumerate() {
        let value = palette
            .iter()
            .position(|candidate| candidate == state)
            .unwrap_or(0) as u64;
        let long = index / per_long;
        let shift = (index % per_long) as u32 * bits;
        data[long] |= value << shift;
    }
    for long in data {
        out.extend_from_slice(&long.to_be_bytes());
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_biome_everywhere_is_a_single_value_container() {
        let mut out = Vec::new();
        write_palette(&mut out, &biome_cells(&[7; 16]), MIN_BIOME_BITS, MAX_BIOME_BITS).unwrap();
        assert_eq!(out, vec![0, 7]);
    }

    #[test]
    fn two_biomes_use_a_one_bit_palette() {
        let mut biomes = [1; 16];
        biomes[15] = 2;
        let mut out = Vec::new();
        write_palette(&mut out, &biome_cells(&biomes), MIN_BIOME_BITS, MAX_BIOME_BITS).unwrap();
        // Bits por índice, tamaño de la paleta y las dos entradas.
        assert_eq!(out[0], 1);
        assert_eq!(out[1], 2);
        assert_eq!(&out[2..4], &[1, 2]);
    }
}
