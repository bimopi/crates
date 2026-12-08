
#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::data_pack::game_data_dir;

    /// El generador del data pack, o `None` si no hay datos (la prueba se omite).
    fn generator(seed: i64) -> Option<VanillaChunkGen> {
        let root = game_data_dir()?;
        Some(VanillaChunkGen::new(&root, seed).expect("no se pudo cargar el generador"))
    }

    /// Salta la prueba si no hay data pack, como el resto de pruebas de generación.
    macro_rules! generator {
        ($seed:expr) => {
            match generator($seed) {
                Some(generator) => generator,
                None => {
                    eprintln!("sin MC_DATA_DIR: prueba omitida");
                    return;
                }
            }
        };
    }

    fn index(local_x: i32, y: i32, local_z: i32) -> usize {
        cell_index(local_x, (y - MIN_Y) as usize, local_z)
    }

    /// El bloque sólido (ni aire ni fluido) más alto de una columna del chunk.
    fn top_solid(chunk: &GeneratedChunk, local_x: i32, local_z: i32) -> (i32, i32) {
        for y in (MIN_Y..=MAX_Y).rev() {
            let state = chunk.block_states[index(local_x, y, local_z)];
            if state != BLOCK_STATE_AIR && !fluid::is_fluid(state) {
                return (y, state);
            }
        }
        (MIN_Y, BLOCK_STATE_AIR)
    }

    /// Busca un chunk cuyo bioma a y = 70 sea el pedido, muestreado como en `chunk_biomes`.
    fn find_chunk(gen: &mut VanillaChunkGen, biome: &str) -> (i32, i32) {
        for cx in -60..60 {
            for cz in -60..60 {
                if gen.biome_name(cx * 16 + 8, 70, cz * 16 + 8) == biome {
                    return (cx, cz);
                }
            }
        }
        panic!("no se encontró un chunk de {biome}");
    }

    #[test]
    #[ignore]
    fn timing_a_single_chunk() {
        let Some(root) = game_data_dir() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let started = std::time::Instant::now();
        let mut generator = VanillaChunkGen::new(&root, WORLD_SEED).expect("generador");
        let buildup = started.elapsed();
        let started = std::time::Instant::now();
        let chunk = generator.generate(0, 0).expect("chunk (0,0)");
        println!(
            "CHUNK_TIMING construccion={buildup:?} un_chunk={:?} no_aire={}",
            started.elapsed(),
            chunk
                .block_states
                .iter()
                .filter(|state| **state != BLOCK_STATE_AIR)
                .count()
        );
    }

    #[test]
    fn a_chunk_has_the_right_shape_and_layers() {
        let mut gen = generator!(12_345);
        let chunk = gen.generate(0, 0).expect("chunk (0,0)");
        assert_eq!(chunk.block_states.len(), SECTION_COUNT * 4096);
        // Abajo hay terreno (no aire) y arriba todo es aire.
        assert_ne!(chunk.block_states[index(0, MIN_Y, 0)], BLOCK_STATE_AIR);
        assert_eq!(chunk.block_states[index(0, MAX_Y, 0)], BLOCK_STATE_AIR);
        // Los 16 biomas son nombres del registro.
        for biome in &chunk.biomes {
            assert!(biome.starts_with("minecraft:"), "bioma raro: {biome}");
        }
    }

    #[test]
    fn the_number_of_non_air_blocks_is_reasonable() {
        let mut gen = generator!(12_345);
        let chunk = gen.generate(0, 0).expect("chunk (0,0)");
        let total = SECTION_COUNT * 4096;
        let non_air = chunk
            .block_states
            .iter()
            .filter(|state| **state != BLOCK_STATE_AIR)
            .count();
        // Ni un chunk vacío de aire ni uno macizo de piedra de arriba abajo.
        assert!(non_air > total / 20, "casi todo aire: {non_air} de {total}");
        assert!(
            non_air < total,
            "todo el chunk es sólido: {non_air} de {total}"
        );
        // En (0,0) hay superficie de océano: una parte importante es agua.
        let water = chunk
            .block_states
            .iter()
            .filter(|state| fluid::is_water(**state))
            .count();
        assert!(water > 1000, "sin agua en un océano: {water}");
    }

    #[test]
    fn the_same_seed_and_chunk_give_the_same_blocks() {
        // Dos generadores distintos: si algo dependiera del orden de un mapa, cambiaría.
        let mut first = generator!(12_345);
        let mut second = generator!(12_345);
        let (cx, cz) = find_chunk(&mut first, "minecraft:plains");
        let a = first.generate(cx, cz).expect("chunk A");
        let b = second.generate(cx, cz).expect("chunk B");
        assert_eq!(a, b, "el mismo chunk cambió entre dos generadores");
        // Y el mismo generador, dos veces seguidas.
        let c = first.generate(cx, cz).expect("chunk C");
        assert_eq!(a, c, "el mismo generador dio dos chunks distintos");
    }

    #[test]
    fn surfaces_follow_the_biome() {
        let mut gen = generator!(12_345);

        // Llanura: hierba en la superficie.
        let (px, pz) = find_chunk(&mut gen, "minecraft:plains");
        let plains = gen.generate(px, pz).expect("chunk de llanura");
        assert!(
            plains
                .biomes
                .iter()
                .any(|biome| biome == "minecraft:plains"),
            "la celda de llanura no se guardó: {:?}",
            plains.biomes
        );
        let (_, top) = top_solid(&plains, 8, 8);
        assert!(
            top == 9 || top == 8,
            "la superficie de la llanura no es hierba: estado {top}"
        );

        // Océano: agua hasta el nivel del mar y un fondo de grava o arena.
        let ocean = gen.generate(0, 0).expect("chunk de océano");
        assert_eq!(
            // Como vanilla (`FluidStatus.at`): el agua llega hasta `sea_level - 1`.
            ocean.block_states[index(8, SEA_LEVEL - 1, 8)],
            BLOCK_STATE_WATER,
            "el océano no llega al nivel del mar"
        );
        let (_, floor) = top_solid(&ocean, 8, 8);
        assert!(
            floor == 127 || floor == 121,
            "el fondo del océano no es grava ni arena: estado {floor}"
        );

        // Nieve: un bioma nevado pone nieve encima de la hierba.
        let (sx, sz) = find_chunk(&mut gen, "minecraft:snowy_plains");
        let snowy = gen.generate(sx, sz).expect("chunk nevado");
        let snow = snowy
            .block_states
            .iter()
            .filter(|state| **state == 8598)
            .count();
        assert!(
            snow > 0,
            "un chunk nevado sin nieve, biomas {:?}",
            snowy.biomes
        );
    }

    #[test]
    fn different_seeds_produce_different_chunks() {
        let mut first = generator!(12_345);
        let mut second = generator!(987_654_321);
        let a = first.generate(0, 0).expect("chunk seed A");
        let b = second.generate(0, 0).expect("chunk seed B");
        assert_ne!(
            a.block_states, b.block_states,
            "dos semillas distintas deben generar terreno distinto"
        );
    }
}
