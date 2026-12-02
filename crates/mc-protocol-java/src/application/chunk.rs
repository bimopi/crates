//! Chunks y luz: se rehacen las paletas con los ids del cliente.
//!
//! Formato de 26.3 (igual en 26.1 y 26.2 salvo las máscaras de luz, ViaVersion
//! `ChunkType26_1` y `BlockItemPacketRewriter26_3.handleLightMasks`):
//! `x i32, z i32, mapas de altura, longitud + secciones, entidades de bloque, luz`.
//! Cada sección: `i16 bloques no aire, i16 fluidos, contenedor de bloques,
//! contenedor de biomas`. Un contenedor: `u8 bits`; 0 = un solo valor (VarInt);
//! hasta el máximo indirecto, paleta (VarInt n + n VarInt) y longs; por encima, ids
//! directos con los bits de la paleta global. Desde 1.21.5 los longs no llevan longitud.

use super::wire::{write_varint, Reader, WireError, WireResult};

pub const SECTION_CELLS: usize = 4096;
pub const BIOME_CELLS: usize = 64;

/// Cómo se codifica un tipo de contenedor (bloques o biomas) en un lado.
#[derive(Debug, Clone, Copy)]
pub struct ContainerFormat {
    pub cells: usize,
    /// Bits mínimos de una paleta indirecta (4 en bloques, 1 en biomas).
    pub min_bits: u32,
    /// Bits máximos de una paleta indirecta (8 en bloques, 3 en biomas).
    pub max_bits: u32,
    /// Bits de la paleta global: techo de log2 del tamaño del registro.
    pub global_bits: u32,
}

impl ContainerFormat {
    pub const fn blocks(global_bits: u32) -> Self {
        Self {
            cells: SECTION_CELLS,
            min_bits: 4,
            max_bits: 8,
            global_bits,
        }
    }

    pub const fn biomes(global_bits: u32) -> Self {
        Self {
            cells: BIOME_CELLS,
            min_bits: 1,
            max_bits: 3,
            global_bits,
        }
    }
}

/// Lee un contenedor y devuelve el valor de cada celda.
pub fn read_container(reader: &mut Reader<'_>, format: ContainerFormat) -> WireResult<Vec<i32>> {
    let bits = u32::from(reader.u8()?);
    if bits == 0 {
        let value = reader.varint()?;
        return Ok(vec![value; format.cells]);
    }
    let (palette, bits) = if bits <= format.max_bits {
        let length = reader.length()?;
        let mut palette = Vec::with_capacity(length);
        for _ in 0..length {
            palette.push(reader.varint()?);
        }
        (Some(palette), bits.max(format.min_bits))
    } else {
        (None, format.global_bits)
    };
    let per_long = (64 / bits) as usize;
    let longs = format.cells.div_ceil(per_long);
    let mask = (1u64 << bits) - 1;
    let mut cells = Vec::with_capacity(format.cells);
    for _ in 0..longs {
        let long = reader.i64()? as u64;
        for slot in 0..per_long {
            if cells.len() == format.cells {
                break;
            }
            let raw = ((long >> (slot as u32 * bits)) & mask) as usize;
            let value = match &palette {
                Some(palette) => *palette
                    .get(raw)
                    .ok_or(WireError::Untranslatable("índice de paleta fuera de rango"))?,
                None => raw as i32,
            };
            cells.push(value);
        }
    }
    Ok(cells)
}

/// Escribe un contenedor como lo haría vanilla: un valor, paleta o ids directos.
pub fn write_container(out: &mut Vec<u8>, cells: &[i32], format: ContainerFormat) {
    let mut palette: Vec<i32> = Vec::new();
    for &value in cells {
        if !palette.contains(&value) {
            palette.push(value);
            if palette.len() > (1 << format.max_bits) {
                break;
            }
        }
    }
    if palette.len() == 1 {
        out.push(0);
        write_varint(out, palette[0]);
        return;
    }
    let mut bits = format.min_bits;
    while (1usize << bits) < palette.len() {
        bits += 1;
    }
    if bits > format.max_bits {
        let bits = format.global_bits;
        out.push(bits as u8);
        write_packed(
            out,
            cells.iter().map(|value| *value as u64),
            cells.len(),
            bits,
        );
        return;
    }
    out.push(bits as u8);
    write_varint(out, palette.len() as i32);
    for value in &palette {
        write_varint(out, *value);
    }
    let indices = cells
        .iter()
        .map(|value| palette.iter().position(|entry| entry == value).unwrap_or(0) as u64);
    write_packed(out, indices, cells.len(), bits);
}

fn write_packed(out: &mut Vec<u8>, values: impl Iterator<Item = u64>, count: usize, bits: u32) {
    let per_long = (64 / bits) as usize;
    let mut data = vec![0u64; count.div_ceil(per_long)];
    let mask = (1u64 << bits) - 1;
    for (index, value) in values.enumerate() {
        let shift = (index % per_long) as u32 * bits;
        data[index / per_long] |= (value & mask) << shift;
    }
    for long in data {
        out.extend_from_slice(&long.to_be_bytes());
    }
}

/// Traduce la parte del chunk que va tras `x` y `z`: secciones, entidades de bloque y luz.
pub struct ChunkRewrite<'a> {
    pub server_blocks: ContainerFormat,
    pub server_biomes: ContainerFormat,
    pub client_blocks: ContainerFormat,
    pub client_biomes: ContainerFormat,
    pub block_state: &'a dyn Fn(i32) -> i32,
    pub biome: &'a dyn Fn(i32) -> i32,
    /// Las máscaras de luz del cliente son arrays de longs (26.2 y anteriores).
    pub light_masks_as_longs: bool,
}

impl ChunkRewrite<'_> {
    pub fn chunk(&self, reader: &mut Reader<'_>, out: &mut Vec<u8>) -> WireResult<()> {
        out.extend_from_slice(reader.take(8)?); // x y z
                                                // Mapas de altura: tipo, longs. No cambian entre 26.1 y 26.3.
        let heightmaps = reader.length()?;
        write_varint(out, heightmaps as i32);
        for _ in 0..heightmaps {
            write_varint(out, reader.varint()?);
            let longs = reader.length()?;
            write_varint(out, longs as i32);
            out.extend_from_slice(reader.take(longs * 8)?);
        }
        let size = reader.length()?;
        let sections = reader.take(size)?;
        let mut rewritten = Vec::with_capacity(size);
        let mut sections = Reader::new(sections);
        while !sections.is_empty() {
            rewritten.extend_from_slice(sections.take(4)?);
            let blocks = read_container(&mut sections, self.server_blocks)?;
            let blocks: Vec<i32> = blocks
                .into_iter()
                .map(|state| (self.block_state)(state))
                .collect();
            write_container(&mut rewritten, &blocks, self.client_blocks);
            let biomes = read_container(&mut sections, self.server_biomes)?;
            let biomes: Vec<i32> = biomes
                .into_iter()
                .map(|biome| (self.biome)(biome))
                .collect();
            write_container(&mut rewritten, &biomes, self.client_biomes);
        }
        write_varint(out, rewritten.len() as i32);
        out.extend_from_slice(&rewritten);
        // Entidades de bloque: su tipo y su NBT cambian entre versiones. Hoy el
        // servidor no manda ninguna; si llegan, se quitan en vez de mandar ids malos.
        let block_entities = reader.length()?;
        for _ in 0..block_entities {
            reader.take(3)?;
            reader.varint()?;
            super::wire::skip_network_nbt(reader)?;
        }
        write_varint(out, 0);
        self.light(reader, out)
    }

    /// Cuatro máscaras y las dos listas de arrays de 2048 bytes.
    pub fn light(&self, reader: &mut Reader<'_>, out: &mut Vec<u8>) -> WireResult<()> {
        for _ in 0..4 {
            let length = reader.length()?;
            let bytes = reader.take(length)?;
            if self.light_masks_as_longs {
                write_bit_set_as_longs(out, bytes);
            } else {
                write_varint(out, length as i32);
                out.extend_from_slice(bytes);
            }
        }
        out.extend_from_slice(reader.rest());
        Ok(())
    }
}

/// `BitSet.toByteArray` (26.3) -> `BitSet.toLongArray` (26.2 y anteriores): los mismos
/// bits, en longs de 64 en orden little-endian dentro de cada long.
pub fn write_bit_set_as_longs(out: &mut Vec<u8>, bytes: &[u8]) {
    let longs = bytes.len().div_ceil(8);
    write_varint(out, longs as i32);
    for chunk in bytes.chunks(8) {
        let mut padded = [0u8; 8];
        padded[..chunk.len()].copy_from_slice(chunk);
        out.extend_from_slice(&u64::from_le_bytes(padded).to_be_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCKS_26_3: ContainerFormat = ContainerFormat::blocks(16);
    const BIOMES: ContainerFormat = ContainerFormat::biomes(7);

    #[test]
    fn a_single_value_container_stays_single() {
        let mut out = Vec::new();
        write_container(&mut out, &[5; 64], BIOMES);
        assert_eq!(out, vec![0, 5]);
        assert_eq!(
            read_container(&mut Reader::new(&out), BIOMES).unwrap(),
            vec![5; 64]
        );
    }

    #[test]
    fn indirect_and_direct_containers_roundtrip() {
        let mut cells = vec![0; SECTION_CELLS];
        for (index, cell) in cells.iter_mut().enumerate() {
            *cell = (index % 3) as i32 * 7;
        }
        let mut out = Vec::new();
        write_container(&mut out, &cells, BLOCKS_26_3);
        assert_eq!(out[0], 4, "tres valores: paleta de 4 bits");
        assert_eq!(
            read_container(&mut Reader::new(&out), BLOCKS_26_3).unwrap(),
            cells
        );

        let many: Vec<i32> = (0..SECTION_CELLS as i32).map(|i| i % 300).collect();
        let mut out = Vec::new();
        write_container(&mut out, &many, ContainerFormat::blocks(15));
        assert_eq!(
            out[0], 15,
            "más de 256 valores: ids directos con los bits del cliente"
        );
        assert_eq!(
            read_container(&mut Reader::new(&out), ContainerFormat::blocks(15)).unwrap(),
            many
        );
    }

    #[test]
    fn light_masks_become_long_arrays() {
        // Bits 0 y 9: bytes [0x01, 0x02] -> un long 0x0201.
        let mut out = Vec::new();
        write_bit_set_as_longs(&mut out, &[0x01, 0x02]);
        assert_eq!(out, vec![1, 0, 0, 0, 0, 0, 0, 0x02, 0x01]);
        out.clear();
        write_bit_set_as_longs(&mut out, &[]);
        assert_eq!(out, vec![0]);
    }
}
