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
include!("vanilla_chunk/new_to_density.rs");
include!("vanilla_chunk/generator_to_surfaces_follow_the_biome.rs");
