//! Generación de chunks completos con el generador de terreno de vanilla 26.3.
//!
//! Reúne las piezas ya portadas y verificadas: el árbol de densidad del overworld
//! (`VanillaWorldgen` + `Router`, compilado en un `DensityProgram`), la elección de
//! biomas multi-ruido (`ParameterList`) y las reglas de superficie (`SurfaceRules` +
//! `SurfaceSystem`). El resultado es la lista de estados de bloque de un chunk de
//! 16×384×16 y sus 16 biomas.
//!
//! Todo lo inmutable (árbol compilado, ruidos, reglas, biomas) vive en un
//! `WorldgenShared` que se construye una vez por datos y semilla y se comparte con `Arc`
//! entre hilos. Cada `VanillaChunkGen` solo añade su memoria de trabajo, así que crear
//! uno por hilo es casi gratis.
//!
//! Los acuíferos (`Aquifer`) están en `worldgen::aquifer` y sus funciones se compilan en
//! el mismo programa; la pizarra profunda y la roca madre salen de las reglas de
//! superficie. La decoración (menas, árboles...) va aparte, en `worldgen::decorator`,
//! cuando el chunk tiene sus vecinos.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::flat_world::{
    BLOCK_STATE_AIR, BLOCK_STATE_STONE, FLOOR_TOP_Y, MIN_Y, SECTION_COUNT, WORLD_HEIGHT,
};
use super::fluid;
use super::vanilla_biomes::{quantize, ParameterList, TargetPoint};
use super::vanilla_compiled::{DensityCompiler, DensityProgram, DensityScratch, NodeId};
use super::vanilla_density::{BinaryOp, Density, Simple, UnaryOp};
use super::vanilla_noise::lerp3;
use super::vanilla_surface::{BlockStates, Rule, SurfaceRules, SurfaceSystem, SurfaceWorld};
use super::vanilla_worldgen::{Router, VanillaWorldgen};
use super::worldgen::aquifer::{AquiferEval, AquiferNoise, AquiferSampler};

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

/// Celdas de bioma (4×4×4) de un chunk: 4 por eje horizontal y 96 en altura.
const BIOME_CELLS_Y: usize = WORLD_HEIGHT / 4;
const BIOME_CELLS: usize = 4 * 4 * BIOME_CELLS_Y;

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

/// Los nodos del programa que forman `final_density` cuando tiene la forma del
/// overworld: `beard + min(squeeze(terreno), noodle)`, con las cinco funciones
/// interpoladas en celdas del mismo tamaño. Ver `fill_final_density`.
struct FinalShape {
    cell_xz: i32,
    cell_y: i32,
    /// Entradas (sin interpolar) de terreno, noodle, grosor y las dos crestas.
    inputs: [NodeId; 5],
    noodle_min: f32,
    noodle_max: f32,
    in_value: f32,
    ridge_scale: f32,
}

/// Los campos del clima del router, en el orden de `TargetPoint`.
struct ClimateNodes {
    temperature: NodeId,
    vegetation: NodeId,
    continents: NodeId,
    erosion: NodeId,
    depth: NodeId,
    ridges: NodeId,
}

/// Todo lo que no cambia entre chunks: se construye una vez por datos y semilla.
struct WorldgenShared {
    program: DensityProgram,
    final_density: NodeId,
    final_shape: Option<FinalShape>,
    climate: ClimateNodes,
    preliminary: NodeId,
    /// Funciones de densidad de las reglas de superficie, por la dirección de su árbol
    /// (las reglas viven aquí y no se copian, así que la dirección es estable).
    surface_densities: Vec<(usize, NodeId)>,
    biomes: ParameterList,
    surface: SurfaceSystem,
    rule: Rule,
    /// Acuíferos de vanilla (`worldgen::aquifer`) y sus seis funciones compiladas, en el
    /// orden de `AquiferNoise::ALL`. Sin ellos, relleno tosco bajo el mar.
    aquifer: Option<(AquiferSampler, [NodeId; 6])>,
}

// `ParameterList` guarda la última hoja encontrada en un `RefCell`; cada generador
// trabaja con su propia copia (`VanillaChunkGen::biomes`), y la de aquí solo se clona.
unsafe impl Sync for WorldgenShared {}
unsafe impl Send for WorldgenShared {}

impl WorldgenShared {
    fn build(data_root: &Path, seed: i64) -> Result<Self, String> {
        let worldgen = Arc::new(VanillaWorldgen::load(data_root, seed)?);
        let blocks = BlockStates::load(&data_root.join(BLOCKS_JSON))?;
        let biomes = ParameterList::load(&data_root.join(BIOME_PARAMETERS))?;
        let rule = SurfaceRules::load(data_root, OVERWORLD_SETTINGS, &blocks, &worldgen)?.rule;
        let router = Router::build(&worldgen, OVERWORLD_SETTINGS)?;
        // El mismo marco que el overworld de vanilla: de -64 a 319, mar en 63.
        let surface = SurfaceSystem::new(&worldgen, &blocks, MIN_Y, MAX_Y, SEA_LEVEL)?;

        let mut compiler = DensityCompiler::new(&worldgen, MIN_Y, WORLD_HEIGHT as i32);
        let final_density = compiler.add(&router.final_density)?;
        let final_shape = match final_parts(&router.final_density) {
            Some(parts) => {
                let mut inputs = [0; 5];
                for (slot, tree) in inputs.iter_mut().zip(parts.inputs) {
                    *slot = compiler.add(tree)?;
                }
                Some(FinalShape {
                    cell_xz: parts.cell_xz,
                    cell_y: parts.cell_y,
                    inputs,
                    noodle_min: parts.noodle_min,
                    noodle_max: parts.noodle_max,
                    in_value: parts.in_value,
                    ridge_scale: parts.ridge_scale,
                })
            }
            None => None,
        };
        let climate = ClimateNodes {
            temperature: compiler.add(&router.temperature)?,
            vegetation: compiler.add(&router.vegetation)?,
            continents: compiler.add(&router.continents)?,
            erosion: compiler.add(&router.erosion)?,
            depth: compiler.add(&router.depth)?,
            ridges: compiler.add(&router.ridges)?,
        };
        let preliminary = compiler.add(&*worldgen.resolved(PRELIMINARY_SURFACE_LEVEL)?)?;
        let mut trees = Vec::new();
        rule_densities(&rule, &mut trees);
        let mut surface_densities = Vec::with_capacity(trees.len());
        for tree in trees {
            surface_densities.push((Arc::as_ptr(tree) as usize, compiler.add(tree)?));
        }
        let aquifer = match AquiferSampler::load(&worldgen, data_root, OVERWORLD_SETTINGS) {
            Ok(Some(sampler)) => {
                let mut nodes = [0; 6];
                for (slot, noise) in nodes.iter_mut().zip(AquiferNoise::ALL) {
                    *slot = compiler.add(sampler.noise(noise))?;
                }
                Some((sampler, nodes))
            }
            _ => None,
        };
        Ok(Self {
            aquifer,
            program: compiler.finish(),
            final_density,
            final_shape,
            climate,
            preliminary,
            surface_densities,
            biomes,
            surface,
            rule,
        })
    }
}

/// Las funciones de densidad que usan las reglas (las vetas de mineral).
fn rule_densities<'a>(rule: &'a Rule, out: &mut Vec<&'a Arc<Density>>) {
    match rule {
        Rule::Block(_) | Rule::Bandlands => {}
        Rule::Condition { then_run, .. } => rule_densities(then_run, out),
        Rule::Sequence(rules) => rules.iter().for_each(|rule| rule_densities(rule, out)),
        Rule::OreVein {
            density,
            richness,
            filler_gap,
            ..
        } => {
            out.extend([density, richness, filler_gap]);
        }
    }
}

/// Generadores ya construidos, por carpeta y semilla. El primero lee el data pack; los
/// demás (uno por hilo y por conexión) comparten el mismo `Arc`.
static SHARED: std::sync::Mutex<Vec<(PathBuf, i64, Arc<WorldgenShared>)>> =
    std::sync::Mutex::new(Vec::new());

fn shared_for(data_root: &Path, seed: i64) -> Result<Arc<WorldgenShared>, String> {
    let mut shared = SHARED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, _, found)) = shared
        .iter()
        .find(|(root, stored, _)| root == data_root && *stored == seed)
    {
        return Ok(Arc::clone(found));
    }
    let built = Arc::new(WorldgenShared::build(data_root, seed)?);
    shared.push((data_root.to_path_buf(), seed, Arc::clone(&built)));
    Ok(built)
}

/// Generador de chunks del overworld: densidad, biomas y superficie. La parte cara es
/// común a todos (`Arc`); cada generador solo tiene su memoria de trabajo, así que se
/// usa desde un hilo a la vez (`&mut self`) y se puede mover entre hilos.
pub struct VanillaChunkGen {
    shared: Arc<WorldgenShared>,
    scratch: DensityScratch,
    /// Memoria aparte para el clima de los biomas: se muestrea en el origen de cada celda
    /// de 4×4×4, otra columna que la del bloque. Con una sola memoria, cada cambio de
    /// columna tiraba la caché plana (los splines del relieve) de las dos.
    climate_scratch: DensityScratch,
    /// Copia propia: guarda la última hoja buscada, como el `ThreadLocal` de vanilla.
    biomes: ParameterList,
    /// Esquinas de las cinco funciones interpoladas del chunk en curso.
    corners: Vec<f32>,
    /// Memoria aparte para las funciones de los acuíferos (otras posiciones y columnas).
    aquifer_scratch: DensityScratch,
    /// `final_density` de cada bloque del chunk en curso (mismo índice que los estados):
    /// los acuíferos la necesitan para las barreras.
    densities: Vec<f32>,
}

// `ParameterList` usa un `RefCell` interno; el generador entero se mueve con él y nunca
// lo comparten dos hilos a la vez (`generate` pide `&mut self`).
unsafe impl Send for VanillaChunkGen {}

impl VanillaChunkGen {
    /// Carga todos los registros del data pack y fija la semilla del mundo. Solo la
    /// primera llamada por datos y semilla lee el data pack; las demás reutilizan lo
    /// ya construido.
    pub fn new(data_root: &Path, seed: i64) -> Result<Self, String> {
        let shared = shared_for(data_root, seed)?;
        Ok(Self {
            scratch: DensityScratch::new(&shared.program),
            climate_scratch: DensityScratch::new(&shared.program),
            biomes: shared.biomes.clone(),
            corners: Vec::new(),
            aquifer_scratch: DensityScratch::new(&shared.program),
            densities: vec![0.0; SECTION_COUNT * 4096],
            shared,
        })
    }

    /// Se conservaba por compatibilidad: la memoria de trabajo ya se recicla sola entre
    /// chunks (por marcas, sin crecer), así que no hay nada que vaciar.
    pub fn clear_caches(&self) {}

    /// Estados de bloque de un chunk (índice = `sección·4096 + y_local·256 + z·16 + x`) y
    /// sus 16 biomas. La misma semilla y coordenadas dan siempre el mismo chunk.
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> Result<GeneratedChunk, String> {
        let shared = Arc::clone(&self.shared);
        let program = &shared.program;
        let mut states = vec![BLOCK_STATE_AIR; SECTION_COUNT * 4096];
        self.scratch.set_chunk(chunk_x, chunk_z);

        // 1. Bloques por densidad: `final_density > 0` pone el bloque por defecto (piedra).
        // TODO: vanilla elige pizarra profunda bajo y = 0 y aplica vetas de mineral aquí;
        // de momento todo lo sólido es piedra.
        match &shared.final_shape {
            Some(shape) => self.fill_final_density(program, shape, chunk_x, chunk_z, &mut states),
            None => {
                for local_z in 0..16i32 {
                    for local_x in 0..16i32 {
                        let x = chunk_x * 16 + local_x;
                        let z = chunk_z * 16 + local_z;
                        for y in MIN_Y..=MAX_Y {
                            let density =
                                self.scratch.sample(program, shared.final_density, x, y, z);
                            self.densities[cell_index(local_x, (y - MIN_Y) as usize, local_z)] =
                                density;
                            if density > 0.0 {
                                states[cell_index(local_x, (y - MIN_Y) as usize, local_z)] =
                                    BLOCK_STATE_STONE;
                            }
                        }
                    }
                }
            }
        }

        // 2. Fluidos: cada hueco decide con los acuíferos de vanilla si es aire de cueva,
        // agua, lava o una barrera de piedra. Si el ajuste no los trae, se llena de agua
        // todo hueco bajo el nivel del mar (la aproximación de antes).
        if let Some((aquifer, nodes)) = &shared.aquifer {
            self.aquifer_scratch.set_chunk(chunk_x, chunk_z);
            let mut noise = CompiledAquifer {
                program,
                nodes,
                scratch: &mut self.aquifer_scratch,
            };
            let densities = &self.densities;
            let (min_x, min_z) = (chunk_x * 16, chunk_z * 16);
            let density = |x: i32, y: i32, z: i32| {
                f64::from(densities[cell_index(x - min_x, (y - MIN_Y) as usize, z - min_z)])
            };
            aquifer.fill_chunk(
                &mut noise,
                chunk_x,
                chunk_z,
                MIN_Y,
                WORLD_HEIGHT as i32,
                &density,
                &mut states,
            );
        } else {
            for state in &mut states[..=(SEA_LEVEL - MIN_Y) as usize * 256 + 255] {
                if *state == BLOCK_STATE_AIR {
                    *state = BLOCK_STATE_WATER;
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
            shared: &shared,
            biomes: &self.biomes,
            scratch: RefCell::new(&mut self.scratch),
            climate_scratch: RefCell::new(&mut self.climate_scratch),
            biome_cells: RefCell::new([None; BIOME_CELLS]),
        };
        shared.surface.build_surface(&shared.rule, &mut world);

        Ok(GeneratedChunk {
            block_states: states,
            biomes,
        })
    }

    /// El bioma de cada celda horizontal de 4×4 del chunk, en orden de filas de z. Se
    /// muestrea el centro de la celda a la altura de su superficie (el nivel del mar si la
    /// columna queda inundada, como en un océano).
    fn chunk_biomes(&mut self, chunk_x: i32, chunk_z: i32, heights: &[i32; 256]) -> [String; 16] {
        std::array::from_fn(|cell| {
            let local_x = (cell % 4) as i32 * 4 + 2;
            let local_z = (cell / 4) as i32 * 4 + 2;
            let top = (heights[(local_z * 16 + local_x) as usize] - 1).clamp(MIN_Y, MAX_Y);
            self.biome_name(chunk_x * 16 + local_x, top, chunk_z * 16 + local_z)
                .to_owned()
        })
    }

    /// El bioma en una posición de bloque, con el clima del router del overworld.
    fn biome_name(&mut self, x: i32, y: i32, z: i32) -> &str {
        let target = target_at(&self.shared, &mut self.climate_scratch, x, y, z);
        self.biomes.find_value(&target)
    }

    /// Nivel de superficie preliminar de cada columna del chunk, ya redondeado hacia abajo.
    fn preliminary_levels(&mut self, chunk_x: i32, chunk_z: i32) -> [i32; 256] {
        let program = &self.shared.program;
        let node = self.shared.preliminary;
        let scratch = &mut self.scratch;
        std::array::from_fn(|cell| {
            let x = chunk_x * 16 + (cell % 16) as i32;
            let z = chunk_z * 16 + (cell / 16) as i32;
            scratch.sample(program, node, x, 0, z).floor() as i32
        })
    }

    /// Rellena la piedra del chunk con la forma del overworld (`FinalShape`).
    ///
    /// Como `NoiseChunk` de vanilla: primero las esquinas de todas las celdas de 4×8×4 del
    /// chunk (5×49×5 por función, columna a columna para que la caché por columna sirva a
    /// toda la altura) y luego cada bloque es una interpolación de su celda.
    fn fill_final_density(
        &mut self,
        program: &DensityProgram,
        shape: &FinalShape,
        chunk_x: i32,
        chunk_z: i32,
        states: &mut [i32],
    ) {
        let (cell_xz, cell_y) = (shape.cell_xz, shape.cell_y);
        let cells_xz = 16 / cell_xz;
        let cells_y = (MAX_Y - MIN_Y + 1) / cell_y;
        let corners_xz = (cells_xz + 1) as usize;
        let corners_y = (cells_y + 1) as usize;
        let per_function = corners_xz * corners_xz * corners_y;
        self.corners.clear();
        self.corners.resize(per_function * 5, 0.0);
        // Índice de una esquina: función, columna (z, x) y altura.
        let at = |function: usize, i: usize, j: usize, k: usize| -> usize {
            function * per_function + (k * corners_xz + i) * corners_y + j
        };
        for k in 0..corners_xz {
            for i in 0..corners_xz {
                let x = chunk_x * 16 + i as i32 * cell_xz;
                let z = chunk_z * 16 + k as i32 * cell_xz;
                for j in 0..corners_y {
                    let y = MIN_Y + j as i32 * cell_y;
                    for (function, &node) in shape.inputs.iter().enumerate() {
                        self.corners[at(function, i, j, k)] =
                            self.scratch.sample(program, node, x, y, z);
                    }
                }
            }
        }

        let corners = &self.corners;
        let densities = &mut self.densities;
        let cell = |function: usize, i: usize, j: usize, k: usize| -> [f32; 8] {
            [
                corners[at(function, i, j, k)],
                corners[at(function, i + 1, j, k)],
                corners[at(function, i, j + 1, k)],
                corners[at(function, i + 1, j + 1, k)],
                corners[at(function, i, j, k + 1)],
                corners[at(function, i + 1, j, k + 1)],
                corners[at(function, i, j + 1, k + 1)],
                corners[at(function, i + 1, j + 1, k + 1)],
            ]
        };
        for cell_z in 0..cells_xz as usize {
            for cell_x in 0..cells_xz as usize {
                for cell_y_index in 0..cells_y as usize {
                    let base_y = MIN_Y + cell_y_index as i32 * cell_y;
                    let terrain_corners = cell(0, cell_x, cell_y_index, cell_z);
                    let noodle_corners = cell(1, cell_x, cell_y_index, cell_z);
                    let thickness_corners = cell(2, cell_x, cell_y_index, cell_z);
                    let ridge_a_corners = cell(3, cell_x, cell_y_index, cell_z);
                    let ridge_b_corners = cell(4, cell_x, cell_y_index, cell_z);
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
                                let noodle_value =
                                    if sample >= shape.noodle_min && sample < shape.noodle_max {
                                        shape.in_value
                                    } else {
                                        let thick = lerp3(alpha, thickness_corners);
                                        let ridge = lerp3(alpha, ridge_a_corners)
                                            .abs()
                                            .max(lerp3(alpha, ridge_b_corners).abs());
                                        thick + ridge * shape.ridge_scale
                                    };
                                let y = base_y + dy;
                                let density = squeezed.min(noodle_value);
                                let local_x = cell_x as i32 * cell_xz + dx;
                                let local_z = cell_z as i32 * cell_xz + dz;
                                let index = cell_index(local_x, (y - MIN_Y) as usize, local_z);
                                densities[index] = density;
                                if density > 0.0 {
                                    states[index] = BLOCK_STATE_STONE;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Las funciones de los acuíferos evaluadas con el programa compilado.
struct CompiledAquifer<'a> {
    program: &'a DensityProgram,
    nodes: &'a [NodeId; 6],
    scratch: &'a mut DensityScratch,
}

impl AquiferEval for CompiledAquifer<'_> {
    fn eval(&mut self, noise: AquiferNoise, x: i32, y: i32, z: i32) -> f64 {
        let node = self.nodes[noise as usize];
        f64::from(self.scratch.sample(self.program, node, x, y, z))
    }
}

/// `Climate.Sampler.sample`: los seis valores del router en la posición del bloque.
fn target_at(
    shared: &WorldgenShared,
    scratch: &mut DensityScratch,
    x: i32,
    y: i32,
    z: i32,
) -> TargetPoint {
    let program = &shared.program;
    let climate = &shared.climate;
    TargetPoint {
        temperature: quantize(scratch.sample(program, climate.temperature, x, y, z)),
        humidity: quantize(scratch.sample(program, climate.vegetation, x, y, z)),
        continentalness: quantize(scratch.sample(program, climate.continents, x, y, z)),
        erosion: quantize(scratch.sample(program, climate.erosion, x, y, z)),
        depth: quantize(scratch.sample(program, climate.depth, x, y, z)),
        weirdness: quantize(scratch.sample(program, climate.ridges, x, y, z)),
    }
}

/// `squeeze` de vanilla: el mismo polinomio que `UnaryOp::Squeeze`.
fn squeeze(value: f32) -> f32 {
    let clamped = value.clamp(-1.0, 1.0);
    clamped / 2.0 - clamped * clamped * clamped / 24.0
}

/// Las piezas de `final_density` cuando tiene la forma del overworld, en árboles.
struct FinalParts<'a> {
    cell_xz: i32,
    cell_y: i32,
    inputs: [&'a Density; 5],
    noodle_min: f32,
    noodle_max: f32,
    in_value: f32,
    ridge_scale: f32,
}

/// Reconoce `final_density` del overworld: `beard + min(squeeze(interpolado), noodle)`,
/// con noodle = `range_choice(interpolado, …, constante, grosor + max(|cresta a|, |cresta b|)·k)`
/// y todo interpolado en celdas del mismo tamaño. Si la forma no es esa, `None` y el
/// llamante usa el recorrido bloque a bloque.
fn final_parts(node: &Density) -> Option<FinalParts<'_>> {
    let Density::Binary {
        op: BinaryOp::Add,
        left,
        right,
    } = node
    else {
        return None;
    };
    if !matches!(
        right.as_ref(),
        Density::Simple(Simple::Beardifier) | Density::Constant(0.0)
    ) {
        return None;
    }
    let Density::Binary {
        op: BinaryOp::Min,
        left,
        right: noodle,
    } = left.as_ref()
    else {
        return None;
    };
    let Density::Unary {
        op: UnaryOp::Squeeze,
        input,
    } = left.as_ref()
    else {
        return None;
    };
    let Density::Interpolated {
        input: terrain,
        cell_size_xz,
        cell_size_y,
    } = input.as_ref()
    else {
        return None;
    };
    let (cell_xz, cell_y) = (*cell_size_xz, *cell_size_y);
    if cell_xz <= 0 || cell_y <= 0 || 16 % cell_xz != 0 {
        return None;
    }
    let height = MAX_Y - MIN_Y + 1;
    if MIN_Y.rem_euclid(cell_y) != 0 || height % cell_y != 0 {
        return None;
    }
    fn interpolated(node: &Density, cell_xz: i32, cell_y: i32) -> Option<&Density> {
        match node {
            Density::Interpolated {
                input,
                cell_size_xz,
                cell_size_y,
            } if *cell_size_xz == cell_xz && *cell_size_y == cell_y => Some(input.as_ref()),
            _ => None,
        }
    }
    let Density::RangeChoice {
        input,
        min_inclusive,
        max_exclusive,
        when_in_range,
        when_out_of_range,
    } = noodle.as_ref()
    else {
        return None;
    };
    let noodle_input = interpolated(input, cell_xz, cell_y)?;
    let Density::Constant(in_value) = when_in_range.as_ref() else {
        return None;
    };
    // La rama cara de noodle también es suma de tres celdas interpoladas del mismo tamaño.
    let Density::Binary {
        op: BinaryOp::Add,
        left: thickness,
        right: ridges,
    } = when_out_of_range.as_ref()
    else {
        return None;
    };
    let thickness = interpolated(thickness, cell_xz, cell_y)?;
    let Density::Binary {
        op: BinaryOp::Mul,
        left: ridge,
        right: scale,
    } = ridges.as_ref()
    else {
        return None;
    };
    let (
        Density::Binary {
            op: BinaryOp::Max,
            left: ridge_a,
            right: ridge_b,
        },
        Density::Constant(scale),
    ) = (ridge.as_ref(), scale.as_ref())
    else {
        return None;
    };
    let (
        Density::Unary {
            op: UnaryOp::Abs,
            input: ridge_a,
        },
        Density::Unary {
            op: UnaryOp::Abs,
            input: ridge_b,
        },
    ) = (ridge_a.as_ref(), ridge_b.as_ref())
    else {
        return None;
    };
    Some(FinalParts {
        cell_xz,
        cell_y,
        inputs: [
            terrain,
            noodle_input,
            thickness,
            interpolated(ridge_a, cell_xz, cell_y)?,
            interpolated(ridge_b, cell_xz, cell_y)?,
        ],
        noodle_min: *min_inclusive,
        noodle_max: *max_exclusive,
        in_value: *in_value,
        ridge_scale: *scale,
    })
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
    shared: &'a WorldgenShared,
    biomes: &'a ParameterList,
    scratch: RefCell<&'a mut DensityScratch>,
    climate_scratch: RefCell<&'a mut DensityScratch>,
    /// Bioma ya resuelto por celda de 4×4×4 del chunk, que es la resolución del bioma en
    /// vanilla. Índice `(z·4 + x)·96 + y` de celda.
    biome_cells: RefCell<[Option<&'a str>; BIOME_CELLS]>,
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
            Some((local_x, local_z)) => {
                self.states[cell_index(local_x, (y - MIN_Y) as usize, local_z)]
            }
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
        let cell_x = key.0 - self.min_x.div_euclid(4);
        let cell_z = key.2 - self.min_z.div_euclid(4);
        let cell_y = key.1 - MIN_Y.div_euclid(4);
        let index = if (0..4).contains(&cell_x)
            && (0..4).contains(&cell_z)
            && (0..BIOME_CELLS_Y as i32).contains(&cell_y)
        {
            Some(((cell_z * 4 + cell_x) as usize) * BIOME_CELLS_Y + cell_y as usize)
        } else {
            None
        };
        if let Some(index) = index {
            if let Some(found) = self.biome_cells.borrow()[index] {
                return found == name;
            }
        }
        let target = target_at(
            self.shared,
            &mut self.climate_scratch.borrow_mut(),
            key.0 * 4,
            key.1 * 4,
            key.2 * 4,
        );
        let found = self.biomes.find_value(&target);
        if let Some(index) = index {
            self.biome_cells.borrow_mut()[index] = Some(found);
        }
        found == name
    }

    fn preliminary_surface_level(&self, x: i32, z: i32) -> i32 {
        match self.local(x, z) {
            Some((local_x, local_z)) => self.prelims[(local_z * 16 + local_x) as usize],
            None => MIN_Y,
        }
    }

    fn density(&self, density: &Density, x: i32, y: i32, z: i32) -> f32 {
        let address = density as *const Density as usize;
        let node = self
            .shared
            .surface_densities
            .iter()
            .find(|(stored, _)| *stored == address)
            .map(|(_, node)| *node)
            .expect("función de densidad de superficie sin compilar");
        let v = self
            .scratch
            .borrow_mut()
            .sample(&self.shared.program, node, x, y, z);
        v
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
}
