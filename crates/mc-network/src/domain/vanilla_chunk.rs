//! Generación de chunks completos con el generador de terreno de vanilla 26.3.
//!
//! Reúne las piezas ya portadas y verificadas: el árbol de densidad del overworld
//! (`VanillaWorldgen` + `Router`), la elección de biomas multi-ruido (`ParameterList` +
//! `ClimateSampler`) y las reglas de superficie (`SurfaceRules` + `SurfaceSystem`). El
//! resultado es la lista de estados de bloque de un chunk de 16×384×16 y sus 16 biomas.
//!
//! Los acuíferos (`Aquifer`) están en `worldgen::aquifer`; la pizarra profunda y la roca
//! madre salen de las reglas de superficie. La decoración (menas, árboles...) va aparte,
//! en `worldgen::decorator`, cuando el chunk tiene sus vecinos.

use std::path::Path;
use std::sync::Arc;

use super::flat_world::{
    BLOCK_STATE_AIR, BLOCK_STATE_STONE, FLOOR_TOP_Y, MIN_Y, SECTION_COUNT, WORLD_HEIGHT,
};
use super::fluid;
use super::vanilla_biomes::{ClimateSampler, ParameterList};
use super::vanilla_density::{BinaryOp, Density, Simple, UnaryOp};
use super::vanilla_noise::lerp3;
use super::vanilla_surface::{BlockStates, Rule, SurfaceRules, SurfaceSystem, SurfaceWorld};
use super::vanilla_worldgen::{Router, VanillaWorldgen};

/// Semilla del mundo mientras no haya archivo de configuración. Es la del generador
/// de terreno anterior (`terrain::SEED`): con ella el origen (0,0) cae en un bosque
/// sobre hierba. No se guarda, porque con la misma semilla el terreno sale igual.
pub const WORLD_SEED: i64 = 0x5EED_0C0F_FEE1_2026;

/// Nivel del mar del overworld (`sea_level` del ajuste de ruido de vanilla).
pub const SEA_LEVEL: i32 = FLOOR_TOP_Y;
/// `y` más alta del mundo: la última que cabe en las 24 secciones.
pub const MAX_Y: i32 = MIN_Y + WORLD_HEIGHT as i32 - 1;
/// Estado de una fuente de agua, el que se usa para rellenar océanos y lagos.
pub const BLOCK_STATE_WATER: i32 = fluid::WATER;

/// Ruta del registro de bloques dentro del data pack.
const BLOCKS_JSON: &str = "blocks.json";
/// Ruta de los parámetros de bioma del overworld.
const BIOME_PARAMETERS: &str = "worldgen/biome_parameters/overworld.json";
/// El ajuste de ruido del overworld.
const OVERWORLD_SETTINGS: &str = "overworld";
/// La función de densidad que da el nivel de superficie preliminar por columna.
const PRELIMINARY_SURFACE_LEVEL: &str = "minecraft:overworld/preliminary_surface_level";

/// El chunk generado: los estados de bloque y sus 16 biomas.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedChunk {
    /// Estados de bloque en el orden del paquete: `sección·4096 + y_local·256 + z·16 + x`,
    /// con `y_local = y - MIN_Y` y `x`/`z` dentro del chunk. El mismo índice que
    /// `WorldState::chunk_block_states`.
    pub block_states: Vec<i32>,
    /// Bioma de cada celda horizontal de 4×4, en orden de filas de z (`fila·4 + columna`).
    /// El nombre es del registro `worldgen/biome`, p. ej. `minecraft:plains`.
    pub biomes: [String; 16],
}

/// Generador de chunks del overworld: densidad, biomas y superficie.
pub struct VanillaChunkGen {
    worldgen: Arc<VanillaWorldgen>,
    router: Arc<Router>,
    biomes: ParameterList,
    sampler: ClimateSampler,
    surface: SurfaceSystem,
    rule: Rule,
    preliminary_surface: Arc<Density>,
    /// Acuíferos de vanilla (`worldgen::aquifer`). Sin ellos, relleno tosco bajo el mar.
    aquifer: Option<Arc<super::worldgen::aquifer::AquiferSampler>>,
}

/// Datos del data pack ya leídos, por carpeta y semilla. El primer generador los
/// construye; los siguientes (uno por núcleo) solo copian los árboles y vacían las cachés.
struct PackTemplate {
    root: std::path::PathBuf,
    seed: i64,
    worldgen: VanillaWorldgen,
    blocks: Arc<BlockStates>,
    biomes: ParameterList,
    rule: Rule,
}

fn pack_template(data_root: &Path, seed: i64) -> Result<PackTemplate, String> {
    let worldgen = VanillaWorldgen::load(data_root, seed)?;
    let blocks = Arc::new(BlockStates::load(&data_root.join(BLOCKS_JSON))?);
    let biomes = ParameterList::load(&data_root.join(BIOME_PARAMETERS))?;
    let rule = SurfaceRules::load(data_root, OVERWORLD_SETTINGS, &blocks, &worldgen)?.rule;
    Ok(PackTemplate {
        root: data_root.to_path_buf(),
        seed,
        worldgen,
        blocks,
        biomes,
        rule,
    })
}

static PACKS: std::sync::Mutex<Vec<PackTemplate>> = std::sync::Mutex::new(Vec::new());

impl VanillaChunkGen {
    /// Carga todos los registros del data pack y fija la semilla del mundo.
    pub fn new(data_root: &Path, seed: i64) -> Result<Self, String> {
        let (worldgen, blocks, biomes, rule) = {
            let mut packs = PACKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let found = packs.iter().position(|pack| pack.root == data_root && pack.seed == seed);
            let template = if let Some(index) = found {
                &packs[index]
            } else {
                packs.push(pack_template(data_root, seed)?);
                packs.last().expect("la plantilla se acaba de insertar")
            };
            (
                Arc::new(template.worldgen.blank_copy()),
                Arc::clone(&template.blocks),
                template.biomes.clone(),
                template.rule.clone(),
            )
        };
        let router = Arc::new(Router::build(&worldgen, OVERWORLD_SETTINGS)?);
        let sampler = ClimateSampler::new(router.clone());
        // El mismo marco que el overworld de vanilla: de -64 a 319, mar en 63.
        let surface = SurfaceSystem::new(worldgen.clone(), &blocks, MIN_Y, MAX_Y, SEA_LEVEL)?;
        let preliminary_surface = worldgen.resolved(PRELIMINARY_SURFACE_LEVEL)?;
        let aquifer = super::worldgen::aquifer::AquiferSampler::load(&worldgen, data_root, OVERWORLD_SETTINGS)
            .ok()
            .flatten()
            .map(Arc::new);
        Ok(Self {
            worldgen,
            router,
            biomes,
            sampler,
            surface,
            rule,
            preliminary_surface,
            aquifer,
        })
    }

    /// Descarta la memoria por bloque que el generador guarda de cada evaluación
    /// (`Cache`). Se llama entre chunks: sin esto la memoización crece con el mundo
    /// entero. Los ruidos ya creados se conservan.
    pub fn clear_caches(&self) {
        self.worldgen.clear_caches();
    }

    /// Estados de bloque de un chunk (índice = `sección·4096 + y_local·256 + z·16 + x`) y
    /// sus 16 biomas. La misma semilla y coordenadas dan siempre el mismo chunk.
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> Result<GeneratedChunk, String> {
        let mut states = vec![BLOCK_STATE_AIR; SECTION_COUNT * 4096];

        // 1. Bloques por densidad: `final_density > 0` pone el bloque por defecto (piedra).
        // TODO: vanilla elige pizarra profunda bajo y = 0 y aplica vetas de mineral aquí;
        // de momento todo lo sólido es piedra.
        if !fill_final_density(
            &self.worldgen,
            &self.router.final_density,
            chunk_x,
            chunk_z,
            &mut states,
        ) {
            for local_z in 0..16i32 {
                for local_x in 0..16i32 {
                    let x = chunk_x * 16 + local_x;
                    let z = chunk_z * 16 + local_z;
                    for y in MIN_Y..=MAX_Y {
                        if self.worldgen.eval(&self.router.final_density, x, y, z) > 0.0 {
                            states[cell_index(local_x, (y - MIN_Y) as usize, local_z)] = BLOCK_STATE_STONE;
                        }
                    }
                }
            }
        }

        // 2. Fluidos: cada hueco decide con los acuíferos de vanilla si es aire de cueva,
        // agua, lava o una barrera de piedra. Si el ajuste no los trae, se llena de agua
        // todo hueco bajo el nivel del mar (la aproximación de antes).
        if let Some(aquifer) = &self.aquifer {
            let worldgen = &self.worldgen;
            let final_density = &self.router.final_density;
            let density = |x: i32, y: i32, z: i32| f64::from(worldgen.eval(final_density, x, y, z));
            aquifer.fill_chunk(worldgen, chunk_x, chunk_z, MIN_Y, WORLD_HEIGHT as i32, &density, &mut states);
        } else {
        for local_z in 0..16i32 {
            for local_x in 0..16i32 {
                for local_y in 0..=(SEA_LEVEL - MIN_Y) as usize {
                    let index = cell_index(local_x, local_y, local_z);
                    if states[index] == BLOCK_STATE_AIR {
                        states[index] = BLOCK_STATE_WATER;
                    }
                }
            }
        }
        }

        // Alturas del terreno (bloque no aire más alto, más uno) y nivel de superficie
        // preliminar de cada columna. La superficie los usa para decidir dónde empieza.
        let heights = column_heights(&states);
        let prelims = self.preliminary_levels(chunk_x, chunk_z);

        // 3. Biomas de las 16 celdas de 4×4, desde el muestreador de vanilla. Se muestrean
        // en la superficie de la columna (o en el nivel del mar, si es un océano), que es
        // la altura a la que el bioma describe lo que ve el jugador.
        let biomes = self.chunk_biomes(chunk_x, chunk_z, &heights);

        // 4. Superficie: reescribe la primera capa con hierba, arena, nieve, terracota…
        let mut world = ChunkWorld {
            min_x: chunk_x * 16,
            min_z: chunk_z * 16,
            states: &mut states,
            heights,
            prelims,
            sampler: &self.sampler,
            biomes: &self.biomes,
            biome_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        };
        self.surface.build_surface(&self.rule, &mut world);

        Ok(GeneratedChunk { block_states: states, biomes })
    }

    /// El bioma de cada celda horizontal de 4×4 del chunk, en orden de filas de z. Se
    /// muestrea el centro de la celda a la altura de su superficie (el nivel del mar si la
    /// columna queda inundada, como en un océano).
    fn chunk_biomes(&self, chunk_x: i32, chunk_z: i32, heights: &[i32; 256]) -> [String; 16] {
        std::array::from_fn(|cell| {
            let local_x = (cell % 4) as i32 * 4 + 2;
            let local_z = (cell / 4) as i32 * 4 + 2;
            let top = (heights[(local_z * 16 + local_x) as usize] - 1).clamp(MIN_Y, MAX_Y);
            self.biome_name(chunk_x * 16 + local_x, top, chunk_z * 16 + local_z)
                .to_owned()
        })
    }

    /// El bioma en una posición de bloque, con el muestreador de clima del overworld.
    fn biome_name(&self, x: i32, y: i32, z: i32) -> &str {
        let target = self.sampler.target_at(x, y, z);
        self.biomes.find_value(&target)
    }

    /// Nivel de superficie preliminar de cada columna del chunk, ya redondeado hacia abajo.
    fn preliminary_levels(&self, chunk_x: i32, chunk_z: i32) -> [i32; 256] {
        std::array::from_fn(|cell| {
            let x = chunk_x * 16 + (cell % 16) as i32;
            let z = chunk_z * 16 + (cell / 16) as i32;
            self.worldgen
                .eval(&self.preliminary_surface, x, 0, z)
                .floor() as i32
        })
    }
}

/// `squeeze` de vanilla: el mismo polinomio que `UnaryOp::Squeeze`.
fn squeeze(value: f32) -> f32 {
    let clamped = value.clamp(-1.0, 1.0);
    clamped / 2.0 - clamped * clamped * clamped / 24.0
}

/// Rellena la piedra del chunk sin entrar en `eval` por cada bloque.
///
/// `final_density` del overworld es `beard + min(squeeze(interpolado), noodle)`.
/// Las dos ramas interpolan en celdas de 4×8×4: se calculan las esquinas una vez y el
/// resto de la celda es un lerp. Si la forma no es esa, devuelve `false` y el llamante
/// usa el recorrido bloque a bloque.
fn fill_final_density(
    worldgen: &VanillaWorldgen,
    node: &Density,
    chunk_x: i32,
    chunk_z: i32,
    states: &mut [i32],
) -> bool {
    let Density::Binary { op: BinaryOp::Add, left, right } = node else {
        return false;
    };
    if !matches!(right.as_ref(), Density::Simple(Simple::Beardifier) | Density::Constant(0.0)) {
        return false;
    }
    let Density::Binary { op: BinaryOp::Min, left, right: noodle } = left.as_ref() else {
        return false;
    };
    let Density::Unary { op: UnaryOp::Squeeze, input } = left.as_ref() else {
        return false;
    };
    let Density::Interpolated { input: terrain, cell_size_xz, cell_size_y } = input.as_ref() else {
        return false;
    };
    let (cell_xz, cell_y) = (*cell_size_xz, *cell_size_y);
    if cell_xz <= 0 || cell_y <= 0 || 16 % cell_xz != 0 {
        return false;
    }
    let height = MAX_Y - MIN_Y + 1;
    if MIN_Y.rem_euclid(cell_y) != 0 || height % cell_y != 0 {
        return false;
    }
    let noodle_cell = match noodle.as_ref() {
        Density::RangeChoice { input, min_inclusive, max_exclusive, when_in_range, when_out_of_range } => {
            match input.as_ref() {
                Density::Interpolated { input, cell_size_xz: nx, cell_size_y: ny }
                    if *nx == cell_xz && *ny == cell_y =>
                {
                    Some((input.as_ref(), *min_inclusive, *max_exclusive, when_in_range.as_ref(), when_out_of_range.as_ref()))
                }
                _ => None,
            }
        }
        _ => None,
    };
    let Some((noodle_input, noodle_min, noodle_max, when_in, when_out)) = noodle_cell else {
        return false;
    };
    let Density::Constant(_) = when_in else {
        return false;
    };
    // La rama cara de noodle también es suma de tres celdas interpoladas del mismo tamaño.
    let caves = match when_out {
        Density::Binary { op: BinaryOp::Add, left, right } => match (left.as_ref(), right.as_ref()) {
            (
                Density::Interpolated { input: thickness, cell_size_xz: tx, cell_size_y: ty },
                Density::Binary { op: BinaryOp::Mul, left: ridge, right: scale },
            ) if *tx == cell_xz && *ty == cell_y => match (ridge.as_ref(), scale.as_ref()) {
                (
                    Density::Binary { op: BinaryOp::Max, left: ridge_a, right: ridge_b },
                    Density::Constant(scale),
                ) => match (ridge_a.as_ref(), ridge_b.as_ref()) {
                    (
                        Density::Unary { op: UnaryOp::Abs, input: ridge_a },
                        Density::Unary { op: UnaryOp::Abs, input: ridge_b },
                    ) => match (ridge_a.as_ref(), ridge_b.as_ref()) {
                        (
                            Density::Interpolated { input: ridge_a, cell_size_xz: ax, cell_size_y: ay },
                            Density::Interpolated { input: ridge_b, cell_size_xz: bx, cell_size_y: by },
                        ) if *ax == cell_xz && *ay == cell_y && *bx == cell_xz && *by == cell_y => {
                            Some((thickness.as_ref(), ridge_a.as_ref(), ridge_b.as_ref(), *scale))
                        }
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    let Some((thickness, ridge_a, ridge_b, ridge_scale)) = caves else {
        return false;
    };

    let cells_xz = 16 / cell_xz;
    let cells_y = height / cell_y;
    let in_value = match when_in {
        Density::Constant(value) => *value,
        _ => return false,
    };
    for cell_z in 0..cells_xz {
        for cell_x in 0..cells_xz {
            let base_x = chunk_x * 16 + cell_x * cell_xz;
            let base_z = chunk_z * 16 + cell_z * cell_xz;
            for cell_y_index in 0..cells_y {
                let base_y = MIN_Y + cell_y_index * cell_y;
                let terrain_corners = worldgen.cell_corners(terrain, base_x, base_y, base_z, cell_xz, cell_y);
                let noodle_corners = worldgen.cell_corners(noodle_input, base_x, base_y, base_z, cell_xz, cell_y);
                let thickness_corners = worldgen.cell_corners(thickness, base_x, base_y, base_z, cell_xz, cell_y);
                let ridge_a_corners = worldgen.cell_corners(ridge_a, base_x, base_y, base_z, cell_xz, cell_y);
                let ridge_b_corners = worldgen.cell_corners(ridge_b, base_x, base_y, base_z, cell_xz, cell_y);
                for dz in 0..cell_xz {
                    for dx in 0..cell_xz {
                        for dy in 0..cell_y {
                            let alpha = [
                                dx as f32 / cell_xz as f32,
                                dy as f32 / cell_y as f32,
                                dz as f32 / cell_xz as f32,
                            ];
                            let squeezed = squeeze(lerp3(alpha, terrain_corners));
                            let sample = lerp3(alpha, noodle_corners);
                            let noodle_value = if sample >= noodle_min && sample < noodle_max {
                                in_value
                            } else {
                                let thick = lerp3(alpha, thickness_corners);
                                let ridge = lerp3(alpha, ridge_a_corners)
                                    .abs()
                                    .max(lerp3(alpha, ridge_b_corners).abs());
                                thick + ridge * ridge_scale
                            };
                            let y = base_y + dy;
                            if squeezed.min(noodle_value) > 0.0 {
                                let local_x = cell_x * cell_xz + dx;
                                let local_z = cell_z * cell_xz + dz;
                                states[cell_index(local_x, (y - MIN_Y) as usize, local_z)] = BLOCK_STATE_STONE;
                            }
                        }
                    }
                }
            }
        }
    }
    true
}

/// Índice de una celda en `block_states`, con las coordenadas locales del chunk.
/// Igual que `WorldState::chunk_local_index`: `y_local = y - MIN_Y`.
#[inline]
fn cell_index(local_x: i32, local_y: usize, local_z: i32) -> usize {
    (local_y / 16) * 4096 + (local_y % 16) * 256 + local_z as usize * 16 + local_x as usize
}

/// Altura del bloque no aire más alto de cada columna, más uno (el valor de un `Heightmap`
/// `WORLD_SURFACE_WG`). Índice = `z·16 + x`, con el aire valiendo `MIN_Y` si la columna
/// está vacía.
fn column_heights(states: &[i32]) -> [i32; 256] {
    let mut heights = [MIN_Y; 256];
    for local_z in 0..16i32 {
        for local_x in 0..16i32 {
            let mut top = MIN_Y;
            for local_y in (0..WORLD_HEIGHT).rev() {
                if states[cell_index(local_x, local_y, local_z)] != BLOCK_STATE_AIR {
                    top = MIN_Y + local_y as i32 + 1;
                    break;
                }
            }
            heights[(local_z * 16 + local_x) as usize] = top;
        }
    }
    heights
}

/// El chunk mientras las reglas de superficie lo reescriben. Lee los bloques ya puestos
/// por la densidad y el agua, y escribe encima.
struct ChunkWorld<'a> {
    min_x: i32,
    min_z: i32,
    states: &'a mut Vec<i32>,
    heights: [i32; 256],
    prelims: [i32; 256],
    sampler: &'a ClimateSampler,
    biomes: &'a ParameterList,
    /// Bioma ya resuelto por celda de 4×4×4, que es la resolución del bioma en vanilla.
    biome_cache: std::cell::RefCell<std::collections::HashMap<(i32, i32, i32), String>>,
}

impl ChunkWorld<'_> {
    /// Coordenadas locales de una posición de bloque, o `None` si cae fuera del chunk.
    fn local(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        let local_x = x - self.min_x;
        let local_z = z - self.min_z;
        if (0..16).contains(&local_x) && (0..16).contains(&local_z) {
            Some((local_x, local_z))
        } else {
            None
        }
    }
}

impl SurfaceWorld for ChunkWorld<'_> {
    fn chunk_min_x(&self) -> i32 {
        self.min_x
    }

    fn chunk_min_z(&self) -> i32 {
        self.min_z
    }

    fn min_y(&self) -> i32 {
        MIN_Y
    }

    fn max_y(&self) -> i32 {
        MAX_Y
    }

    fn block(&self, x: i32, y: i32, z: i32) -> i32 {
        if !(MIN_Y..=MAX_Y).contains(&y) {
            return BLOCK_STATE_AIR;
        }
        match self.local(x, z) {
            Some((local_x, local_z)) => self.states[cell_index(local_x, (y - MIN_Y) as usize, local_z)],
            None => BLOCK_STATE_AIR,
        }
    }

    fn set_block(&mut self, x: i32, y: i32, z: i32, state: i32) {
        if !(MIN_Y..=MAX_Y).contains(&y) {
            return;
        }
        if let Some((local_x, local_z)) = self.local(x, z) {
            self.states[cell_index(local_x, (y - MIN_Y) as usize, local_z)] = state;
        }
    }

    fn surface_height(&self, x: i32, z: i32) -> i32 {
        match self.local(x, z) {
            Some((local_x, local_z)) => self.heights[(local_z * 16 + local_x) as usize],
            None => MIN_Y,
        }
    }

    fn has_biome(&self, x: i32, y: i32, z: i32, name: &str) -> bool {
        // El bioma de vanilla vive en celdas de 4×4×4 y se muestrea en su origen.
        let key = (x.div_euclid(4), y.div_euclid(4), z.div_euclid(4));
        if let Some(found) = self.biome_cache.borrow().get(&key) {
            return found == name;
        }
        let target = self.sampler.target_at(key.0 * 4, key.1 * 4, key.2 * 4);
        let found = self.biomes.find_value(&target).to_owned();
        let matches = found == name;
        self.biome_cache.borrow_mut().insert(key, found);
        matches
    }

    fn preliminary_surface_level(&self, x: i32, z: i32) -> i32 {
        match self.local(x, z) {
            Some((local_x, local_z)) => self.prelims[(local_z * 16 + local_x) as usize],
            None => MIN_Y,
        }
    }
}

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
    fn find_chunk(gen: &VanillaChunkGen, biome: &str) -> (i32, i32) {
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
            chunk.block_states.iter().filter(|state| **state != BLOCK_STATE_AIR).count()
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
        assert!(non_air < total, "todo el chunk es sólido: {non_air} de {total}");
        // En (0,0) hay superficie de océano: una parte importante es agua.
        let water = chunk.block_states.iter().filter(|state| fluid::is_water(**state)).count();
        assert!(water > 1000, "sin agua en un océano: {water}");
    }

    #[test]
    fn the_same_seed_and_chunk_give_the_same_blocks() {
        // Dos generadores distintos: si algo dependiera del orden de un mapa, cambiaría.
        let mut first = generator!(12_345);
        let mut second = generator!(12_345);
        let (cx, cz) = find_chunk(&first, "minecraft:plains");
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
        let (px, pz) = find_chunk(&gen, "minecraft:plains");
        let plains = gen.generate(px, pz).expect("chunk de llanura");
        assert!(
            plains.biomes.iter().any(|biome| biome == "minecraft:plains"),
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
        let (sx, sz) = find_chunk(&gen, "minecraft:snowy_plains");
        let snowy = gen.generate(sx, sz).expect("chunk nevado");
        let snow = snowy.block_states.iter().filter(|state| **state == 8598).count();
        assert!(snow > 0, "un chunk nevado sin nieve, biomas {:?}", snowy.biomes);
    }
}
