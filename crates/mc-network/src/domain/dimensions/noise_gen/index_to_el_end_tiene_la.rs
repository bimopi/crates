
fn index(local_x: i32, y: i32, local_z: i32) -> usize {
    (y - MIN_Y) as usize * 256 + local_z as usize * 16 + local_x as usize
}

/// El chunk mientras las reglas de superficie lo reescriben.
struct NoiseChunkWorld<'a> {
    min_x: i32,
    min_z: i32,
    min_y: i32,
    max_y: i32,
    states: &'a mut Vec<i32>,
    biomes: &'a [String; 16],
    shared: &'a CompiledNoise,
    scratch: RefCell<&'a mut DensityScratch>,
}

impl NoiseChunkWorld<'_> {
    fn local(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let local_x = x - self.min_x;
        let local_z = z - self.min_z;
        if (0..16).contains(&local_x)
            && (0..16).contains(&local_z)
            && (MIN_Y..MIN_Y + WORLD_HEIGHT as i32).contains(&y)
        {
            Some(index(local_x, y, local_z))
        } else {
            None
        }
    }
}

impl SurfaceWorld for NoiseChunkWorld<'_> {
    fn density(&self, density: &Density, x: i32, y: i32, z: i32) -> f32 {
        let address = density as *const Density as usize;
        let node = self
            .shared
            .surface_densities
            .iter()
            .find(|(stored, _)| *stored == address)
            .map(|(_, node)| *node)
            .expect("función de densidad de superficie sin compilar");
        self.scratch
            .borrow_mut()
            .sample(&self.shared.program, node, x, y, z)
    }

    fn chunk_min_x(&self) -> i32 {
        self.min_x
    }

    fn chunk_min_z(&self) -> i32 {
        self.min_z
    }

    fn min_y(&self) -> i32 {
        self.min_y
    }

    fn max_y(&self) -> i32 {
        self.max_y
    }

    fn block(&self, x: i32, y: i32, z: i32) -> i32 {
        self.local(x, y, z)
            .map_or(BLOCK_STATE_AIR, |index| self.states[index])
    }

    fn set_block(&mut self, x: i32, y: i32, z: i32, state: i32) {
        if let Some(index) = self.local(x, y, z) {
            self.states[index] = state;
        }
    }

    fn surface_height(&self, x: i32, z: i32) -> i32 {
        let mut y = self.max_y;
        while y >= self.min_y {
            if self.block(x, y, z) != BLOCK_STATE_AIR {
                return y + 1;
            }
            y -= 1;
        }
        self.min_y
    }

    fn has_biome(&self, x: i32, _y: i32, z: i32, name: &str) -> bool {
        let cell_x = (x - self.min_x).clamp(0, 15) / 4;
        let cell_z = (z - self.min_z).clamp(0, 15) / 4;
        self.biomes[(cell_z * 4 + cell_x) as usize] == name
    }

    fn preliminary_surface_level(&self, _x: i32, _z: i32) -> i32 {
        // `chunk_surface_level` es 0 en los dos ajustes.
        self.min_y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::data_pack::game_data_dir;

    #[test]
    fn los_puntos_del_nether() {
        assert_eq!(nether_biome(0, 0), "minecraft:nether_wastes");
        assert_eq!(
            nether_biome(0, quantize(-0.6)),
            "minecraft:soul_sand_valley"
        );
        assert_eq!(nether_biome(quantize(0.5), 0), "minecraft:crimson_forest");
        assert_eq!(nether_biome(0, quantize(0.9)), "minecraft:warped_forest");
        assert_eq!(nether_biome(quantize(-0.9), 0), "minecraft:basalt_deltas");
    }

    fn generator(dimension: Dimension) -> Option<NoiseDimensionGen> {
        let root = game_data_dir()?;
        Some(NoiseDimensionGen::new(&root, 0x5EED, dimension).expect("generador"))
    }

    fn count(states: &[i32], state: i32) -> usize {
        states.iter().filter(|&&s| s == state).count()
    }

    #[test]
    fn el_nether_tiene_roca_madre_lava_y_nada_debajo_de_cero() {
        let Some(mut generator) = generator(Dimension::Nether) else {
            eprintln!("sin datos del juego: prueba omitida");
            return;
        };
        let chunk = generator.generate(3, -2).expect("chunk");
        let states = &chunk.block_states;
        let bedrock = 88;
        let netherrack = 8_667;
        // Roca madre en el suelo (y = 0) y el techo (y = 127), en todas las columnas.
        for column in 0..256 {
            assert_eq!(states[index(0, 0, 0) + column], bedrock, "suelo");
            assert_eq!(states[index(0, 127, 0) + column], bedrock, "techo");
        }
        assert!(count(states, netherrack) > 1000);
        // Por debajo de y = 0 y por encima de 127, aire.
        assert!(states[..index(0, 0, 0)]
            .iter()
            .all(|&s| s == BLOCK_STATE_AIR));
        assert!(states[index(0, 128, 0)..]
            .iter()
            .all(|&s| s == BLOCK_STATE_AIR));
        assert!(chunk
            .biomes
            .iter()
            .all(|biome| NETHER_BIOMES.contains(&biome.as_str())));
        // Determinista.
        generator.clear_caches();
        assert_eq!(generator.generate(3, -2).expect("chunk"), chunk);
    }

    #[test]
    fn el_end_tiene_la_isla_central_y_vacio_alrededor() {
        let Some(mut generator) = generator(Dimension::End) else {
            eprintln!("sin datos del juego: prueba omitida");
            return;
        };
        let end_stone = 11_211;
        let center = generator.generate(0, 0).expect("chunk");
        assert!(
            count(&center.block_states, end_stone) > 1000,
            "la isla central"
        );
        assert!(center
            .biomes
            .iter()
            .all(|biome| biome == "minecraft:the_end"));
        generator.clear_caches();
        // Entre la isla central y las exteriores no hay nada.
        let void = generator.generate(40, 0).expect("chunk");
        assert_eq!(count(&void.block_states, end_stone), 0);
    }
}
