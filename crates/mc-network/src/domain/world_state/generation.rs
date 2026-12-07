use super::vanilla_chunk::GeneratedChunk;

/// Terreno generado de un chunk: los bloques, los biomas de sus 16 celdas de 4×4 y
/// dos alturas por columna. Lo llena el generador de vanilla cuando el chunk entra en
/// juego; el mundo solo guarda encima los cambios del jugador.
#[derive(Debug)]
pub(crate) struct ChunkTerrain {
    /// Estados de bloque en el orden del paquete: `sección·4096 + y_local·256 + z·16 + x`.
    /// En `u16`: los 35 723 estados de 26.3 caben, y el chunk ocupa la mitad (≈200 KB).
    pub(crate) block_states: Vec<u16>,
    /// Nombre del bioma de cada celda de 4×4, en orden de filas de z.
    pub(crate) biomes: [String; 16],
    /// `y` del bloque no aire más alto de cada columna, índice `z·16 + x`. Es el techo
    /// que tapa el cielo, para la luz de los chunks sin ediciones.
    sky_tops: [i32; 256],
    /// `y` del bloque sólido (sin fluidos) más alto de cada columna, o `MIN_Y` si no hay.
    heights: [i32; 256],
    /// La decoración (árboles, menas...) ya pasó por este chunk. Viaja con él al
    /// almacén de regiones.
    pub(crate) decorated: bool,
}

impl ChunkTerrain {
    /// Terreno a partir del chunk que da el generador de vanilla.
    fn from_generated(chunk: GeneratedChunk) -> Self {
        let block_states = chunk.block_states.iter().map(|&state| state as u16).collect();
        Self::from_states(block_states, chunk.biomes, false)
    }

    /// Terreno a partir de sus bloques (generados o leídos del almacén). Las dos
    /// alturas se calculan de una pasada por columna.
    fn from_states(block_states: Vec<u16>, biomes: [String; 16], decorated: bool) -> Self {
        let mut sky_tops = [MIN_Y; 256];
        let mut heights = [MIN_Y; 256];
        for local_z in 0..16i32 {
            for local_x in 0..16i32 {
                let column = (local_z * 16 + local_x) as usize;
                for y in (MIN_Y..MIN_Y + WORLD_HEIGHT as i32).rev() {
                    let state = i32::from(block_states[chunk_local_index(BlockCoord::new(local_x, y, local_z))]);
                    if state != BLOCK_STATE_AIR {
                        if sky_tops[column] == MIN_Y {
                            sky_tops[column] = y;
                        }
                        if heights[column] == MIN_Y && !fluid::is_fluid(state) {
                            heights[column] = y;
                        }
                        if heights[column] != MIN_Y {
                            break;
                        }
                    }
                }
            }
        }
        Self {
            block_states,
            biomes,
            sky_tops,
            heights,
            decorated,
        }
    }

    /// El suelo plano de las pruebas: piedra hasta `FLOOR_TOP_Y` y aire encima.
    #[cfg(test)]
    fn flat() -> Self {
        let mut block_states = vec![BLOCK_STATE_AIR as u16; SECTION_COUNT * 4096];
        for y in MIN_Y..=super::flat_world::FLOOR_TOP_Y {
            for local_z in 0..16i32 {
                for local_x in 0..16i32 {
                    block_states[chunk_local_index(BlockCoord::new(local_x, y, local_z))] =
                        BLOCK_STATE_STONE as u16;
                }
            }
        }
        Self {
            block_states,
            biomes: std::array::from_fn(|_| super::flat_world::PLAINS_BIOME.to_owned()),
            sky_tops: [super::flat_world::FLOOR_TOP_Y; 256],
            heights: [super::flat_world::FLOOR_TOP_Y; 256],
            decorated: false,
        }
    }

    /// Estado de bloque de una posición del chunk. Fuera del mundo, aire.
    pub(crate) fn block(&self, position: BlockCoord) -> i32 {
        if !is_in_world(position.y) {
            return BLOCK_STATE_AIR;
        }
        i32::from(self.block_states[chunk_local_index(position)])
    }

    /// La columna de una posición del chunk: altura sólida, bioma y techo de cielo.
    fn column(&self, x: i32, z: i32) -> Column {
        let local_x = x.rem_euclid(16);
        let local_z = z.rem_euclid(16);
        let column = (local_z * 16 + local_x) as usize;
        let cell = ((local_z / 4) * 4 + (local_x / 4)) as usize;
        let biome =
            Biome::from_registry_name(&self.biomes[cell]).unwrap_or(Biome::StonyPeaks);
        Column {
            height: self.heights[column],
            biome,
            sky_top: self.sky_tops[column],
        }
    }

    /// Techo de cielo de las 256 columnas, en orden `z·16 + x`.
    fn sky_tops(&self) -> [i32; 256] {
        self.sky_tops
    }
}

impl WorldState {
    /// Columna de una posición: el terreno generado si su chunk ya está en la caché.
    /// Un chunk que aún no se ha generado se trata como vacío.
    pub fn column_at(&self, x: i32, z: i32) -> Column {
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        match self.terrain.get(&chunk) {
            Some(terrain) => terrain.column(x, z),
            None => Column {
                height: MIN_Y,
                biome: Biome::StonyPeaks,
                sky_top: MIN_Y,
            },
        }
    }

    /// ¿Está ya en la caché el terreno de este chunk?
    pub fn has_terrain(&self, chunk_x: i32, chunk_z: i32) -> bool {
        self.terrain.contains_key(&(chunk_x, chunk_z))
    }

    /// Guarda el terreno generado de un chunk.
    pub fn insert_terrain(&mut self, chunk_x: i32, chunk_z: i32, generated: GeneratedChunk) {
        self.terrain
            .insert((chunk_x, chunk_z), ChunkTerrain::from_generated(generated));
        self.terrain_born.insert((chunk_x, chunk_z), Instant::now());
        // La luz guardada de los vecinos se calculó suponiendo este chunk: se rehace.
        for dx in -1..=1 {
            for dz in -1..=1 {
                self.light_cache.remove(&(chunk_x + dx, chunk_z + dz));
            }
        }
    }

    /// Chunks de terreno en memoria.
    pub fn terrain_chunks(&self) -> usize {
        self.terrain.len()
    }

    /// Libera el terreno (≈400 KB por chunk) y la luz guardada de los chunks que nadie
    /// puede estar viendo. Antes se quedaban para siempre: explorar hacía crecer la
    /// memoria sin límite. El generador es determinista, así que un chunk liberado se
    /// regenera igual si alguien vuelve.
    ///
    /// Solo actúa si hay más de `max_chunks` en memoria, y entonces libera los más
    /// lejanos hasta bajar de ese tope: así volver a entrar o a una zona ya visitada no
    /// obliga a regenerar (antes se liberaba todo al minuto de salir y la siguiente
    /// entrada tardaba lo mismo que la primera).
    ///
    /// Nunca libera un chunk que esté a `keep_radius` chunks o menos de algún jugador
    /// (la distancia de vista más margen), que tenga ediciones él o un vecino (el agua,
    /// la luz y la física leen su terreno), que tenga una criatura encima o que se
    /// generase hace menos de `min_age`. Devuelve cuántos se liberaron.
    pub fn evict_far_terrain(
        &mut self,
        players: &[(f64, f64)],
        keep_radius: i32,
        min_age: Duration,
        max_chunks: usize,
    ) -> usize {
        if self.terrain.len() <= max_chunks {
            return 0;
        }
        let player_chunks: Vec<(i32, i32)> = players
            .iter()
            .map(|(x, z)| (x.floor() as i32 >> 4, z.floor() as i32 >> 4))
            .collect();
        let mob_chunks: HashSet<(i32, i32)> = self
            .mobs
            .iter()
            .map(|mob| (mob.x.floor() as i32 >> 4, mob.z.floor() as i32 >> 4))
            .collect();
        let near = |chunk: (i32, i32)| {
            player_chunks.iter().any(|player| {
                (chunk.0 - player.0).abs() <= keep_radius && (chunk.1 - player.1).abs() <= keep_radius
            })
        };
        let mut candidates: Vec<(i32, i32)> = self
            .terrain
            .keys()
            .copied()
            .filter(|chunk| {
                !near(*chunk)
                    && !self.chunk_needs_light(chunk.0, chunk.1)
                    && !mob_chunks.contains(chunk)
                    && self
                        .terrain_born
                        .get(chunk)
                        .is_none_or(|born| born.elapsed() >= min_age)
            })
            .collect();
        // Los más lejanos de todo jugador primero (sin jugadores, del origen).
        let anchors = if player_chunks.is_empty() {
            vec![(0, 0)]
        } else {
            player_chunks.clone()
        };
        let distance = |chunk: &(i32, i32)| {
            anchors
                .iter()
                .map(|anchor| (chunk.0 - anchor.0).abs().max((chunk.1 - anchor.1).abs()))
                .min()
                .unwrap_or(0)
        };
        candidates.sort_by_key(|chunk| std::cmp::Reverse(distance(chunk)));
        let excess = self.terrain.len() - max_chunks;
        candidates.truncate(excess);
        // Lo que cambió desde el último guardado se escribe antes de soltarlo; si el
        // disco falla, el chunk se queda en memoria.
        let doomed: Vec<(i32, i32)> = candidates
            .into_iter()
            .filter(|&chunk| self.persist_before_evict(chunk))
            .collect();
        for chunk in &doomed {
            self.terrain.remove(chunk);
            self.terrain_born.remove(chunk);
            self.light_cache.remove(chunk);
            self.terrain_unsaved.remove(chunk);
        }
        // La luz guardada de chunks lejanos que ya no tienen terreno tampoco sirve.
        let terrain = &self.terrain;
        self.light_cache.retain(|chunk, _| terrain.contains_key(chunk));
        doomed.len()
    }

    /// ¿Está en memoria el terreno del chunk de `position`? Un chunk descargado lee aire,
    /// así que nada que dependa de sus bloques debe decidir sobre él.
    pub fn is_terrain_loaded(&self, position: BlockCoord) -> bool {
        self.terrain
            .contains_key(&(position.x.div_euclid(16), position.z.div_euclid(16)))
    }

    /// Estado de un bloque según el terreno generado, sin contar los cambios del jugador.
    pub fn terrain_block(&self, position: BlockCoord) -> i32 {
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        match self.terrain.get(&chunk) {
            Some(terrain) => terrain.block(position),
            None => BLOCK_STATE_AIR,
        }
    }

    /// Techo de cielo de cada columna de un chunk (`z·16 + x`), para la luz. Un chunk
    /// sin generar devuelve la altura mínima: su luz sería toda de cielo.
    pub fn chunk_sky_tops(&self, chunk_x: i32, chunk_z: i32) -> [i32; 256] {
        self.terrain
            .get(&(chunk_x, chunk_z))
            .map_or([MIN_Y; 256], ChunkTerrain::sky_tops)
    }

    /// Bioma de cada celda de 4×4 del chunk, en el orden que pide el paquete (fila por z).
    pub fn chunk_biomes(&self, chunk_x: i32, chunk_z: i32) -> [String; 16] {
        let mut biomes = self.terrain.get(&(chunk_x, chunk_z)).map_or_else(
            || std::array::from_fn(|_| super::flat_world::PLAINS_BIOME.to_owned()),
            |terrain| terrain.biomes.clone(),
        );
        // El paquete de chunk admite como mucho 8 biomas distintos en la paleta.
        cap_biome_palette(&mut biomes);
        biomes
    }

    /// Altura del terreno de una columna, para la luz de un chunk sin ediciones.
    pub fn surface_at(&self, x: i32, z: i32) -> i32 {
        self.column_at(x, z).height
    }

    /// Altura de pie sobre una columna donde pueden andar criaturas: llanura, con hierba
    /// a la vista y aire encima. Respeta los bloques que haya puesto un jugador. Solo
    /// mira chunks ya generados: no genera al vuelo desde el tic del mundo.
    fn walkable_ground(&self, x: i32, z: i32) -> Option<f64> {
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        let terrain = self.terrain.get(&chunk)?;
        let column = terrain.column(x, z);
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
fn cap_biome_palette(biomes: &mut [String; 16]) {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for biome in biomes.iter() {
        if let Some(entry) = counts.iter_mut().find(|(known, _)| known == biome) {
            entry.1 += 1;
        } else {
            counts.push((biome.clone(), 1));
        }
    }
    if counts.len() <= 8 {
        return;
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let fallback = counts[0].0.clone();
    for biome in biomes.iter_mut() {
        if !counts[..8].iter().any(|(known, _)| known == biome) {
            *biome = fallback.clone();
        }
    }
}

#[cfg(test)]
impl WorldState {
    /// Mundo sin relieve, como el suelo plano de antes: piedra hasta 63 y aire encima.
    pub fn flat() -> Self {
        let mut world = Self::default();
        for chunk_x in -4..=4 {
            for chunk_z in -4..=4 {
                world.terrain.insert((chunk_x, chunk_z), ChunkTerrain::flat());
            }
        }
        world
    }

    /// Suelo plano con hierba en la superficie, para las pruebas de criaturas: piedra
    /// hasta 63 y hierba en 64, en llanura. No usa el generador de vanilla.
    pub fn grass_flat() -> Self {
        let mut world = Self::default();
        for chunk_x in -4..=4 {
            for chunk_z in -4..=4 {
                world.terrain.insert((chunk_x, chunk_z), ChunkTerrain::grass_flat());
            }
        }
        world
    }
}

/// Terreno plano con hierba de las pruebas de criaturas.
#[cfg(test)]
impl ChunkTerrain {
    fn grass_flat() -> Self {
        let top = super::flat_world::FLOOR_TOP_Y + 1;
        let mut terrain = Self::flat();
        for local_z in 0..16i32 {
            for local_x in 0..16i32 {
                terrain.block_states
                    [chunk_local_index(BlockCoord::new(local_x, top, local_z))] = GRASS_BLOCK as u16;
            }
        }
        terrain.sky_tops = [top; 256];
        terrain.heights = [top; 256];
        terrain
    }
}

#[cfg(test)]
mod generation_tests {
    use super::super::vanilla_chunk::{VanillaChunkGen, WORLD_SEED};
    use super::*;
    use crate::adapters::data_pack::game_data_dir;
    use crate::domain::flat_world::BLOCK_STATE_STONE;
    use std::collections::HashSet;

    /// Un generador de vanilla, o `None` si no hay data pack (la prueba se omite).
    fn generator() -> Option<VanillaChunkGen> {
        let root = game_data_dir()?;
        VanillaChunkGen::new(&root, WORLD_SEED).ok()
    }

    /// Salta la prueba si no hay data pack, como el resto de pruebas de generación.
    macro_rules! generator {
        () => {
            match generator() {
                Some(generator) => generator,
                None => {
                    eprintln!("sin MC_DATA_DIR: prueba omitida");
                    return;
                }
            }
        };
    }

    /// Genera un chunk y lo mete en el mundo.
    fn world_with(mut generator: VanillaChunkGen, chunk_x: i32, chunk_z: i32) -> WorldState {
        let mut world = WorldState::default();
        let chunk = generator.generate(chunk_x, chunk_z).expect("chunk generado");
        generator.clear_caches();
        world.insert_terrain(chunk_x, chunk_z, chunk);
        world
    }

    #[test]
    fn the_chunk_states_agree_with_single_block_lookups() {
        let world = world_with(generator!(), 3, -2);
        let (chunk_x, chunk_z) = (3, -2);
        let states = world.chunk_block_states(chunk_x, chunk_z);
        for (local_x, local_z, y) in [(0, 0, 63), (5, 9, 64), (15, 15, 70), (7, 2, -64), (1, 1, 200)] {
            let position = BlockCoord::new(chunk_x * 16 + local_x, y, chunk_z * 16 + local_z);
            assert_eq!(states[chunk_local_index(position)], world.block_state(position), "y={y}");
        }
    }

    #[test]
    fn a_player_block_overrides_the_generated_terrain() {
        let mut world = world_with(generator!(), 0, 0);
        let height = world.column_at(0, 0).height;
        let top = BlockCoord::new(0, height, 0);
        assert_eq!(world.block_state(top), terrain::GRASS_BLOCK, "el origen no es hierba");
        assert!(world.set_block_state(top, BLOCK_STATE_STONE));
        assert_eq!(world.block_state(top), BLOCK_STATE_STONE);
        // El interior sigue siendo el bloque que puso el generador (sólido, sin aire).
        assert_ne!(world.block_state(BlockCoord::new(0, 0, 0)), BLOCK_STATE_AIR);
        assert_ne!(world.block_state(BlockCoord::new(0, MIN_Y, 0)), BLOCK_STATE_AIR);
        assert_eq!(world.block_state(BlockCoord::new(0, 319, 0)), BLOCK_STATE_AIR);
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
    fn leaves_are_solid_and_short_grass_does_not_reset_a_fall() {
        use super::super::foliage;
        let mut world = WorldState::flat();
        // `LeavesBlock`: cubo sólido completo en vanilla, el jugador camina encima.
        assert!(world.set_block_state(BlockCoord::new(0, 64, 0), 294));
        assert!(world.supports_body(0.5, 65.0, 0.5));
        // El pasto corto no tiene colisión y no frena la caída.
        assert!(world.set_block_state(BlockCoord::new(1, 64, 0), foliage::SHORT_GRASS));
        assert!(!world.supports_body(1.5, 65.0, 0.5));
        assert!(world.supports_body(1.5, 64.0, 0.5));
    }

    #[test]
    fn the_generated_chunk_drives_blocks_biomes_and_light() {
        let mut world = world_with(generator!(), 0, 0);
        // Los biomas son nombres del registro y caben en la paleta del paquete.
        let biomes = world.chunk_biomes(0, 0);
        for biome in &biomes {
            assert!(biome.starts_with("minecraft:"), "bioma raro: {biome}");
        }
        assert!(biomes.iter().collect::<HashSet<_>>().len() <= 8);
        // El terreno tiene hierba en la superficie (el origen es un bosque) y sólido abajo.
        let height = world.column_at(8, 8).height;
        assert_eq!(world.block_state(BlockCoord::new(8, height, 8)), terrain::GRASS_BLOCK);
        assert_ne!(world.block_state(BlockCoord::new(8, 40, 8)), BLOCK_STATE_AIR);
        assert_eq!(world.block_state(BlockCoord::new(8, height + 1, 8)), BLOCK_STATE_AIR);
        // La luz de un chunk sin ediciones no revienta y el cielo llega arriba.
        let light = world.light_for_chunk(0, 0);
        assert_eq!(crate::domain::light::sky_at(&light, 8, 319, 8), 15);
        assert!(world.walkable_ground(8, 8).is_some(), "el origen no es una columna de hierba");
    }
}
