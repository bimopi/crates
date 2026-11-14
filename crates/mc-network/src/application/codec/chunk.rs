use crate::domain::flat_world::{BLOCK_STATE_AIR, SECTION_COUNT};
use crate::domain::light::ChunkLight;

use super::error::CodecError;
use super::varint;

const SECTION_CELLS: usize = 4096;
const MIN_INDIRECT_BITS: u32 = 4;
const MAX_INDIRECT_BITS: u32 = 8;
const LIGHT_SECTION_BYTES: usize = 2048;

pub fn write_chunk(
    out: &mut Vec<u8>,
    x: i32,
    z: i32,
    biome_id: i32,
    block_states: &[i32],
    light: &ChunkLight,
) -> Result<(), CodecError> {
    out.extend_from_slice(&x.to_be_bytes());
    out.extend_from_slice(&z.to_be_bytes());
    varint::write(out, 0);
    let sections = section_buffer(biome_id, block_states)?;
    varint::write(out, sections.len() as i32);
    out.extend_from_slice(&sections);
    varint::write(out, 0);
    write_light(out, light);
    Ok(())
}

fn section_buffer(biome_id: i32, block_states: &[i32]) -> Result<Vec<u8>, CodecError> {
    let mut out = Vec::new();
    for section in 0..SECTION_COUNT {
        let cells = &block_states[section * SECTION_CELLS..(section + 1) * SECTION_CELLS];
        let non_air = cells
            .iter()
            .filter(|state| **state != BLOCK_STATE_AIR)
            .count() as i16;
        out.extend_from_slice(&non_air.to_be_bytes());
        out.extend_from_slice(&0i16.to_be_bytes());
        write_block_container(&mut out, cells)?;
        out.push(0);
        varint::write(&mut out, biome_id);
    }
    Ok(out)
}

fn write_block_container(out: &mut Vec<u8>, cells: &[i32]) -> Result<(), CodecError> {
    let mut palette: Vec<i32> = Vec::new();
    for state in cells {
        if !palette.contains(state) {
            palette.push(*state);
        }
    }
    if palette.len() == 1 {
        out.push(0);
        varint::write(out, palette[0]);
        return Ok(());
    }

    let mut bits = MIN_INDIRECT_BITS;
    while (1usize << bits) < palette.len() {
        bits += 1;
    }
    if bits > MAX_INDIRECT_BITS {
        return Err(CodecError::PaletteTooLarge(palette.len()));
    }

    out.push(bits as u8);
    varint::write(out, palette.len() as i32);
    for state in &palette {
        varint::write(out, *state);
    }

    let per_long = (64 / bits) as usize;
    let mut data = vec![0u64; SECTION_CELLS.div_ceil(per_long)];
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
