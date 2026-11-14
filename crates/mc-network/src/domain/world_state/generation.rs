impl WorldState {
    /// Terreno de una columna: el de la caché si su chunk ya se preparó, o el del ruido.
    pub fn column_at(&self, x: i32, z: i32) -> Column {
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        match self.terrain.get(&chunk) {
            Some(columns) => columns[(z.rem_euclid(16) * 16 + x.rem_euclid(16)) as usize],
            None => terrain::column(x, z),
        }
    }

    /// Calcula y guarda el terreno de los chunks que aún no lo tienen, repartiendo el
    /// trabajo entre los núcleos: el ruido por columna es lo más caro de entrar.
    pub fn prepare_terrain(&mut self, chunks: &[(i32, i32)]) {
        let mut missing: Vec<(i32, i32)> = chunks
            .iter()
            .copied()
            .filter(|chunk| !self.terrain.contains_key(chunk))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        if missing.is_empty() {
            return;
        }
        let threads = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .min(missing.len());
        let per_thread = missing.len().div_ceil(threads);
        let computed: Vec<((i32, i32), ChunkColumns)> = std::thread::scope(|scope| {
            let handles: Vec<_> = missing
                .chunks(per_thread)
                .map(|part| {
                    scope.spawn(move || {
                        part.iter()
                            .map(|&chunk| (chunk, generate_terrain(chunk)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().unwrap_or_default())
                .collect()
        });
        self.terrain.extend(computed);
    }

    /// Estado de un bloque según el terreno generado, sin contar los cambios de jugadores.
    pub fn terrain_block(&self, position: BlockCoord) -> i32 {
        if position.y <= FLOOR_TOP_Y {
            return default_block_state(position.y);
        }
        block_in_column(self.column_at(position.x, position.z), position.y)
    }

    /// Columnas de un chunk, en orden z·16 + x.
    pub fn chunk_columns(&self, chunk_x: i32, chunk_z: i32) -> [Column; 256] {
        std::array::from_fn(|index| {
            self.column_at(
                chunk_x * 16 + (index % 16) as i32,
                chunk_z * 16 + (index / 16) as i32,
            )
        })
    }

    /// Bioma de cada celda de 4×4 del chunk, en el orden que pide el paquete (fila por z).
    pub fn chunk_biomes(&self, chunk_x: i32, chunk_z: i32) -> [Biome; 16] {
        std::array::from_fn(|cell| {
            let x = chunk_x * 16 + (cell % 4) as i32 * 4 + 2;
            let z = chunk_z * 16 + (cell / 4) as i32 * 4 + 2;
            self.column_at(x, z).biome
        })
    }

    /// Altura del terreno de una columna, para la luz de un chunk sin ediciones.
    pub fn surface_at(&self, x: i32, z: i32) -> i32 {
        self.column_at(x, z).height
    }

    /// Altura de pie sobre una columna donde pueden andar criaturas: llanura, con hierba
    /// a la vista y aire encima. Respeta los bloques que haya puesto un jugador.
    fn walkable_ground(&self, x: i32, z: i32) -> Option<f64> {
        let column = self.column_at(x, z);
        if column.biome != Biome::Plains {
            return None;
        }
        let top = BlockCoord::new(x, column.height, z);
        let grass = self.block_state(top) == GRASS_BLOCK;
        let open = self.block_state(top.offset((0, 1, 0))) == BLOCK_STATE_AIR;
        (grass && open).then(|| terrain::standing_y(column))
    }
}

/// Las 256 columnas de un chunk, en orden z·16 + x.
type ChunkColumns = Box<[Column; 256]>;

fn generate_terrain((chunk_x, chunk_z): (i32, i32)) -> ChunkColumns {
    Box::new(std::array::from_fn(|index| {
        terrain::column(
            chunk_x * 16 + (index % 16) as i32,
            chunk_z * 16 + (index / 16) as i32,
        )
    }))
}

#[cfg(test)]
impl WorldState {
    /// Mundo sin relieve, como el suelo plano de antes: piedra hasta 63 y aire encima.
    pub fn flat() -> Self {
        let mut world = Self::default();
        for chunk_x in -4..=4 {
            for chunk_z in -4..=4 {
                world.terrain.insert(
                    (chunk_x, chunk_z),
                    Box::new([Column {
                        height: FLOOR_TOP_Y,
                        biome: Biome::Plains,
                    }; 256]),
                );
            }
        }
        world
    }
}

#[cfg(test)]
mod generation_tests {
    use super::*;
    use crate::domain::flat_world::BLOCK_STATE_STONE;

    #[test]
    fn the_chunk_states_agree_with_single_block_lookups() {
        let world = WorldState::default();
        let (chunk_x, chunk_z) = (3, -2);
        let states = world.chunk_block_states(chunk_x, chunk_z);
        for (local_x, local_z, y) in [(0, 0, 63), (5, 9, 64), (15, 15, 70), (7, 2, -64), (1, 1, 200)] {
            let index = ((y - MIN_Y) / 16) as usize * 4096
                + ((y - MIN_Y) % 16) as usize * 256
                + local_z * 16
                + local_x;
            let position = BlockCoord::new(chunk_x * 16 + local_x as i32, y, chunk_z * 16 + local_z as i32);
            assert_eq!(states[index], world.block_state(position), "y={y}");
        }
    }

    #[test]
    fn a_light_source_lights_the_neighbouring_chunk_and_clears_when_removed() {
        use crate::domain::light::block_at;
        const GLOWSTONE: i32 = 8686;
        let mut world = WorldState::flat();
        let source = BlockCoord::new(15, 70, 5);
        world.set_block_state(source, GLOWSTONE);
        let lit = block_at(&world.light_for_chunk(1, 0), 0, 70, 5);
        assert!(lit >= 13, "la luz no cruza al chunk vecino: {lit}");
        world.set_block_state(source, BLOCK_STATE_AIR);
        let dark = block_at(&world.light_for_chunk(1, 0), 0, 70, 5);
        assert_eq!(dark, 0, "la luz sobrevive al quitar la fuente");
    }

    #[test]
    fn a_block_placed_on_the_terrain_overrides_it_and_the_floor_stays_stone() {
        let mut world = WorldState::default();
        let height = world.column_at(0, 0).height;
        let top = BlockCoord::new(0, height, 0);
        assert_eq!(world.block_state(top), terrain::GRASS_BLOCK);
        assert!(world.set_block_state(top, BLOCK_STATE_STONE));
        assert_eq!(world.block_state(top), BLOCK_STATE_STONE);
        assert_eq!(world.block_state(BlockCoord::new(0, 0, 0)), BLOCK_STATE_STONE);
    }
}
