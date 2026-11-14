/// Columnas de un chunk y su vegetación. La vegetación no es un cambio del jugador.
#[derive(Debug)]
struct ChunkTerrain {
    columns: Box<[Column; 256]>,
    decor: HashMap<(u8, i32), i32>,
}

impl WorldState {
    /// Terreno de una columna: el de la caché si su chunk ya se preparó, o el del ruido.
    pub fn column_at(&self, x: i32, z: i32) -> Column {
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        match self.terrain.get(&chunk) {
            Some(terrain) => terrain.columns[(z.rem_euclid(16) * 16 + x.rem_euclid(16)) as usize],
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
        let min_chunk = (
            missing.iter().map(|chunk| chunk.0).min().unwrap_or(0),
            missing.iter().map(|chunk| chunk.1).min().unwrap_or(0),
        );
        let max_chunk = (
            missing.iter().map(|chunk| chunk.0).max().unwrap_or(0),
            missing.iter().map(|chunk| chunk.1).max().unwrap_or(0),
        );
        // Un lote disperso no comparte una zona enorme: cada chunk calcula la suya.
        let wide = (max_chunk.0 - min_chunk.0).max(max_chunk.1 - min_chunk.1) > 48;
        let shared = (!wide).then(|| ColumnGrid::build(min_chunk, max_chunk));
        let shared = shared.as_ref();
        let computed: Vec<((i32, i32), ChunkTerrain)> = std::thread::scope(|scope| {
            let handles: Vec<_> = missing
                .chunks(per_thread)
                .map(|part| {
                    scope.spawn(move || {
                        part.iter()
                            .map(|&chunk| {
                                let own = wide.then(|| ColumnGrid::build(chunk, chunk));
                                let grid = own.as_ref().or(shared).expect("zona de columnas");
                                (chunk, generate_terrain(chunk, grid))
                            })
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
    /// La vegetación del chunk, si ya se preparó, tapa al suelo.
    pub fn terrain_block(&self, position: BlockCoord) -> i32 {
        if let Some(state) = self.decor_at(position) {
            return state;
        }
        block_in_column(self.column_at(position.x, position.z), position.y)
    }

    fn decor_at(&self, position: BlockCoord) -> Option<i32> {
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        let local = (position.z.rem_euclid(16) * 16 + position.x.rem_euclid(16)) as u8;
        self.terrain.get(&chunk)?.decor.get(&(local, position.y)).copied()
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
        let mut biomes = std::array::from_fn(|cell| {
            let x = chunk_x * 16 + (cell % 4) as i32 * 4 + 2;
            let z = chunk_z * 16 + (cell / 4) as i32 * 4 + 2;
            self.column_at(x, z).biome
        });
        // El paquete de chunk admite como mucho 8 biomas distintos en la paleta.
        cap_biome_palette(&mut biomes);
        biomes
    }

    /// Altura del terreno de una columna, para la luz de un chunk sin ediciones.
    pub fn surface_at(&self, x: i32, z: i32) -> i32 {
        self.column_at(x, z).height
    }

    /// Altura de pie sobre una columna donde pueden andar criaturas: llanura, con hierba
    /// a la vista y aire encima. Respeta los bloques que haya puesto un jugador.
    fn walkable_ground(&self, x: i32, z: i32) -> Option<f64> {
        let column = self.column_at(x, z);
        if !column.biome.grassy() {
            return None;
        }
        let top = BlockCoord::new(x, column.height, z);
        let grass = self.block_state(top) == GRASS_BLOCK;
        let open = self.block_state(top.offset((0, 1, 0))) == BLOCK_STATE_AIR;
        (grass && open).then(|| terrain::standing_y(column))
    }
}

/// Si un chunk cae en una esquina de muchos biomas, se queda con los 8 más repetidos.
fn cap_biome_palette(biomes: &mut [Biome; 16]) {
    let mut counts: Vec<(Biome, usize)> = Vec::new();
    for biome in biomes.iter() {
        if let Some(entry) = counts.iter_mut().find(|(known, _)| known == biome) {
            entry.1 += 1;
        } else {
            counts.push((*biome, 1));
        }
    }
    if counts.len() <= 8 {
        return;
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.registry_name().cmp(b.0.registry_name())));
    let fallback = counts[0].0;
    for biome in biomes.iter_mut() {
        if !counts[..8].iter().any(|(known, _)| known == biome) {
            *biome = fallback;
        }
    }
}

/// Columnas de una zona rectangular, calculadas una vez para todo un lote de chunks.
/// La decoración de cada chunk mira hasta un chunk más allá de sus bordes, así que la
/// zona del lote incluye ese margen. Fuera de ella se calcula al vuelo.
struct ColumnGrid {
    min_x: i32,
    min_z: i32,
    width_z: i32,
    width_x: i32,
    columns: Vec<Column>,
}

impl ColumnGrid {
    fn build(min_chunk: (i32, i32), max_chunk: (i32, i32)) -> Self {
        let min_x = (min_chunk.0 - 1) * 16;
        let min_z = (min_chunk.1 - 1) * 16;
        let width_x = (max_chunk.0 - min_chunk.0 + 3) * 16;
        let width_z = (max_chunk.1 - min_chunk.1 + 3) * 16;
        let total = (width_x * width_z) as usize;
        let threads = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .min(total);
        let per_thread = total.div_ceil(threads);
        let columns = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|part| {
                    scope.spawn(move || {
                        let start = part * per_thread;
                        let end = (start + per_thread).min(total);
                        (start..end)
                            .map(|index| {
                                let index = index as i32;
                                terrain::column(min_x + index / width_z, min_z + index % width_z)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().unwrap_or_default())
                .collect()
        });
        Self {
            min_x,
            min_z,
            width_z,
            width_x,
            columns,
        }
    }

    fn column(&self, x: i32, z: i32) -> Column {
        let (dx, dz) = (x - self.min_x, z - self.min_z);
        if (0..self.width_x).contains(&dx) && (0..self.width_z).contains(&dz) {
            self.columns[(dx * self.width_z + dz) as usize]
        } else {
            terrain::column(x, z)
        }
    }
}

fn generate_terrain((chunk_x, chunk_z): (i32, i32), grid: &ColumnGrid) -> ChunkTerrain {
    let mut columns = Box::new(std::array::from_fn(|index| {
        grid.column(
            chunk_x * 16 + (index % 16) as i32,
            chunk_z * 16 + (index / 16) as i32,
        )
    }));
    let (decor, sky) = super::foliage::decorate(chunk_x, chunk_z, &columns, &|x, z| grid.column(x, z));
    for (column, top) in columns.iter_mut().zip(sky) {
        column.sky_top = top;
    }
    ChunkTerrain { columns, decor }
}

#[cfg(test)]
impl WorldState {
    /// Mundo sin relieve, como el suelo plano de antes: piedra hasta 63 y aire encima.
    pub fn flat() -> Self {
        use super::flat_world::FLOOR_TOP_Y;

        let mut world = Self::default();
        for chunk_x in -4..=4 {
            for chunk_z in -4..=4 {
                world.terrain.insert(
                    (chunk_x, chunk_z),
                    ChunkTerrain {
                        columns: Box::new([Column::new(FLOOR_TOP_Y, Biome::Plains); 256]),
                        decor: HashMap::new(),
                    },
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

    #[test]
    fn plants_do_not_stop_a_player_and_a_trunk_does() {
        use super::super::foliage;
        let mut world = WorldState::flat();
        let cell = BlockCoord::new(0, 80, 0);
        assert!(world.set_block_state(cell, foliage::SHORT_GRASS));
        assert!(!world.blocks_body(0.5, 80.0, 0.5));
        assert!(world.set_block_state(cell, 141));
        assert!(world.blocks_body(0.5, 80.0, 0.5));
    }

    #[test]
    fn leaves_do_not_reset_a_fall() {
        let mut world = WorldState::flat();
        assert!(world.set_block_state(BlockCoord::new(0, 64, 0), 294));
        assert!(!world.supports_body(0.5, 65.0, 0.5));
        assert!(world.supports_body(0.5, 64.0, 0.5));
    }

    #[test]
    fn forests_grow_trees_and_grass_and_oceans_hold_water() {
        use super::super::foliage;
        use super::fluid;
        let mut world = WorldState::default();
        let mut forest = None;
        let mut ocean = None;
        let mut seen = std::collections::HashSet::new();
        for x in (-1600..1600).step_by(32) {
            for z in (-1600..1600).step_by(32) {
                let column = terrain::column(x, z);
                seen.insert(column.biome);
                if forest.is_none() && column.biome == Biome::Forest {
                    forest = Some((x, z));
                }
                if ocean.is_none() && column.biome.oceanic() && column.height < terrain::SEA_LEVEL - 1 {
                    ocean = Some((x, z));
                }
            }
        }
        assert!(seen.len() >= 8, "biomas {seen:?}");
        let (x, z) = ocean.expect("no hay océano");
        let surface = world.block_state(BlockCoord::new(x, terrain::SEA_LEVEL, z));
        assert!(
            surface == fluid::WATER || surface == terrain::ICE,
            "superficie {surface} en {x},{z}"
        );
        assert_eq!(world.block_state(BlockCoord::new(x, 40, z)), BLOCK_STATE_STONE);

        let (x, z) = forest.expect("no hay bosque");
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        world.prepare_terrain(&[chunk]);
        let states = world.chunk_block_states(chunk.0, chunk.1);
        let leaves = states.iter().filter(|state| foliage::opacity(**state) == 1).count();
        let grass = states.iter().filter(|state| **state == foliage::SHORT_GRASS).count();
        assert!(leaves > 20, "hojas {leaves}");
        assert!(grass > 0, "sin pasto");
        for section in 0..SECTION_COUNT {
            let cells = &states[section * 4096..(section + 1) * 4096];
            let unique = cells.iter().collect::<std::collections::HashSet<_>>().len();
            assert!(unique <= 256, "sección {section} tiene {unique} estados");
        }
        assert!(world.chunk_biomes(chunk.0, chunk.1).iter().collect::<std::collections::HashSet<_>>().len() <= 8);
        let height = world.column_at(x, z).height;
        let index = ((height - MIN_Y) / 16) as usize * 4096
            + ((height - MIN_Y) % 16) as usize * 256
            + z.rem_euclid(16) as usize * 16
            + x.rem_euclid(16) as usize;
        assert_eq!(states[index], world.block_state(BlockCoord::new(x, height, z)));
    }
    #[test]
    #[ignore]
    fn probe_join_costs() {
        use std::time::Instant;
        let chunks: Vec<(i32, i32)> = (-10..=10).flat_map(|x| (-10..=10).map(move |z| (x, z))).collect();
        let mut world = WorldState::default();
        let started = Instant::now();
        world.prepare_terrain(&chunks);
        let terrain_ms = started.elapsed().as_secs_f64() * 1e3;
        let started = Instant::now();
        let mut states = 0;
        for &(x, z) in &chunks {
            states += world.chunk_block_states(x, z).len();
        }
        let states_ms = started.elapsed().as_secs_f64() * 1e3;
        let started = Instant::now();
        for &(x, z) in &chunks {
            let _ = world.light_for_chunk(x, z);
        }
        let light_ms = started.elapsed().as_secs_f64() * 1e3;
        println!("PROBE_JOIN terreno_ms={terrain_ms:.0} bloques_ms={states_ms:.0} luz_ms={light_ms:.0} celdas={states}");
    }
}
