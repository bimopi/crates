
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
