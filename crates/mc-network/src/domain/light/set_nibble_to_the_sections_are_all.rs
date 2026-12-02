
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
