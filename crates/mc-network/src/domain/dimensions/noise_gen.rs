//! Generador de ruido genérico para el Nether y el End.
//!
//! Es `NoiseBasedChunkGenerator` con los ajustes de cada dimensión
//! (`noise_settings/nether.json` y `end.json`): la densidad final pone el bloque por
//! defecto (roca del Nether, piedra del End) donde es positiva, el fluido por defecto
//! (lava en el Nether, aire en el End) llena lo que queda bajo el nivel del mar, y las
//! reglas de superficie (`material_rule/nether` y `end`) ponen la roca madre del suelo
//! y del techo, la arena de almas, el basalto, el nylium...
//!
//! La densidad es el mismo `DensityProgram` que el overworld. Cada generador solo
//! tiene su memoria (`DensityScratch`); el programa se comparte. Las islas exteriores
//! del End son un nodo del programa (`EndIslands`), con el LCG de `end_islands`.
//!
//! Los dos ajustes tienen los acuíferos y las vetas apagados, así que el fluido es el
//! global (`Aquifer.createDisabled`): `y < sea_level` lleva el fluido por defecto.
//!
//! Diferencia con vanilla: estos ajustes piden `legacy_random_source`, la semilla de
//! sus ruidos sale del LCG de Java y no de Xoroshiro. `VanillaWorldgen` solo sabe
//! sembrar con Xoroshiro, así que la forma del terreno es la del Nether y del End pero
//! no la misma que daría vanilla con la misma semilla. Las islas exteriores del End
//! (`end_outer_islands`) sí usan el LCG exacto (`end_islands`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::super::flat_world::{BLOCK_STATE_AIR, MIN_Y, SECTION_COUNT, WORLD_HEIGHT};
use super::super::vanilla_biomes::quantize;
use super::super::vanilla_chunk::GeneratedChunk;
use super::super::vanilla_compiled::{DensityCompiler, DensityProgram, DensityScratch, NodeId};
use super::super::vanilla_density::Density;
use super::super::vanilla_surface::{BlockStates, Rule, SurfaceRules, SurfaceSystem, SurfaceWorld};
use super::super::vanilla_worldgen::{Router, VanillaWorldgen};
use super::{end_islands, Dimension};

/// Biomas del Nether en el orden del preajuste `minecraft:nether` de
/// `MultiNoiseBiomeSourceParameterList`.
pub const NETHER_BIOMES: [&str; 5] = [
    "minecraft:nether_wastes",
    "minecraft:soul_sand_valley",
    "minecraft:crimson_forest",
    "minecraft:warped_forest",
    "minecraft:basalt_deltas",
];

/// Puntos del preajuste del Nether: temperatura, humedad y desplazamiento (el resto
/// de parámetros son 0).
const NETHER_POINTS: [(f32, f32, f32); 5] = [
    (0.0, 0.0, 0.0),
    (0.0, -0.5, 0.0),
    (0.4, 0.0, 0.0),
    (0.0, 0.5, 0.375),
    (-0.5, 0.0, 0.175),
];

/// El bioma del Nether más cercano a una temperatura y humedad ya cuantizadas. Los
/// cinco puntos son hojas de un solo nodo del R-tree: gana la distancia menor y, a
/// igualdad, el primero (como `Climate.RTree.search`).
pub fn nether_biome(temperature: i64, humidity: i64) -> &'static str {
    let mut best = (i64::MAX, 0usize);
    for (index, &(t, h, offset)) in NETHER_POINTS.iter().enumerate() {
        let dt = temperature - quantize(t);
        let dh = humidity - quantize(h);
        let doff = quantize(offset);
        let distance = dt * dt + dh * dh + doff * doff;
        if distance < best.0 {
            best = (distance, index);
        }
    }
    NETHER_BIOMES[best.1]
}

/// Lo leído del data pack para una dimensión, que se comparte entre generadores.
struct Template {
    root: PathBuf,
    seed: i64,
    dimension: Dimension,
    shared: Arc<CompiledNoise>,
}

/// Programa de densidad y reglas. Inmutable: cada hilo tiene su `DensityScratch`.
struct CompiledNoise {
    program: DensityProgram,
    final_density: NodeId,
    temperature: NodeId,
    vegetation: NodeId,
    erosion: NodeId,
    surface_densities: Vec<(usize, NodeId)>,
    rule: Rule,
    surface: SurfaceSystem,
    settings: Settings,
}

/// Los campos del ajuste de ruido que usa el generador.
#[derive(Debug, Clone, Copy)]
struct Settings {
    default_block: i32,
    default_fluid: i32,
    noise_min_y: i32,
    noise_height: i32,
    sea_level: i32,
}

static TEMPLATES: Mutex<Vec<Template>> = Mutex::new(Vec::new());

fn read_settings(
    root: &Path,
    dimension: Dimension,
    blocks: &BlockStates,
) -> Result<Settings, String> {
    let path = root.join(format!(
        "worldgen/noise_settings/{}.json",
        dimension.noise_settings()
    ));
    let text =
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let state = |field: &str| -> Result<i32, String> {
        let entry = value
            .get(field)
            .ok_or_else(|| format!("ajuste sin {field}"))?;
        let name = entry
            .as_str()
            .or_else(|| entry.get("Name").and_then(serde_json::Value::as_str))
            .ok_or_else(|| format!("{field} no válido"))?;
        blocks.resolve(name)
    };
    let noise = value.get("noise").ok_or("ajuste sin noise")?;
    let int = |object: &serde_json::Value, field: &str| -> Result<i32, String> {
        object
            .get(field)
            .and_then(serde_json::Value::as_i64)
            .map(|number| number as i32)
            .ok_or_else(|| format!("ajuste sin {field}"))
    };
    Ok(Settings {
        default_block: state("default_block")?,
        default_fluid: state("default_fluid")?,
        noise_min_y: int(noise, "min_y")?,
        noise_height: int(noise, "height")?,
        sea_level: int(&value, "sea_level")?,
    })
}

fn template(root: &Path, seed: i64, dimension: Dimension) -> Result<Template, String> {
    let worldgen = Arc::new(VanillaWorldgen::load(root, seed)?);
    let blocks = BlockStates::load(&root.join("blocks.json"))?;
    let rule = SurfaceRules::load(root, dimension.noise_settings(), &blocks, &worldgen)?.rule;
    let settings = read_settings(root, dimension, &blocks)?;
    let router = Router::build(&worldgen, dimension.noise_settings())?;
    let max_y = settings.noise_min_y + settings.noise_height - 1;
    let surface = SurfaceSystem::new(
        &worldgen,
        &blocks,
        settings.noise_min_y,
        max_y,
        settings.sea_level,
    )?;
    let shared = Arc::new(compile(
        &worldgen, &router, rule, surface, settings, seed, dimension,
    )?);
    Ok(Template {
        root: root.to_path_buf(),
        seed,
        dimension,
        shared,
    })
}

/// Aplana el router y las vetas de la superficie. El marco vertical es el del ajuste
/// (0..128), para que la rejilla de las celdas interpoladas encaje con el chunk.
fn compile(
    worldgen: &VanillaWorldgen,
    router: &Router,
    rule: Rule,
    surface: SurfaceSystem,
    settings: Settings,
    seed: i64,
    dimension: Dimension,
) -> Result<CompiledNoise, String> {
    let mut compiler = DensityCompiler::new(worldgen, settings.noise_min_y, settings.noise_height);
    if dimension == Dimension::End {
        compiler.enable_end_islands(seed);
    }
    let final_density = compiler.add(&router.final_density)?;
    let temperature = compiler.add(&router.temperature)?;
    let vegetation = compiler.add(&router.vegetation)?;
    let erosion = compiler.add(&router.erosion)?;
    let mut trees = Vec::new();
    rule_densities(&rule, &mut trees);
    let mut surface_densities = Vec::with_capacity(trees.len());
    for tree in trees {
        surface_densities.push((Arc::as_ptr(tree) as usize, compiler.add(tree)?));
    }
    Ok(CompiledNoise {
        program: compiler.finish(),
        final_density,
        temperature,
        vegetation,
        erosion,
        surface_densities,
        rule,
        surface,
        settings,
    })
}

/// Las funciones de densidad de las reglas (las vetas). El Nether y el End las traen
/// apagadas; si un ajuste las enciende, salen del mismo programa.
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
        } => out.extend([density, richness, filler_gap]),
    }
}

/// Generador de chunks del Nether o del End.
pub struct NoiseDimensionGen {
    dimension: Dimension,
    shared: Arc<CompiledNoise>,
    scratch: DensityScratch,
}

impl NoiseDimensionGen {
    /// Carga (o copia de la plantilla) el generador de una dimensión que no es el
    /// overworld.
    pub fn new(root: &Path, seed: i64, dimension: Dimension) -> Result<Self, String> {
        if dimension == Dimension::Overworld {
            return Err("el overworld usa VanillaChunkGen".to_owned());
        }
        let shared = {
            let mut templates = TEMPLATES.lock().unwrap_or_else(PoisonError::into_inner);
            let found = templates
                .iter()
                .position(|t| t.root == root && t.seed == seed && t.dimension == dimension);
            let entry = match found {
                Some(index) => &templates[index],
                None => {
                    templates.push(template(root, seed, dimension)?);
                    templates.last().expect("recién insertada")
                }
            };
            Arc::clone(&entry.shared)
        };
        Ok(Self {
            dimension,
            scratch: DensityScratch::new(&shared.program),
            shared,
        })
    }

    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    /// La memoria de trabajo se recicla sola entre chunks.
    pub fn clear_caches(&self) {}

    /// Bloques y biomas de un chunk. Misma semilla y coordenadas, mismo chunk.
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> Result<GeneratedChunk, String> {
        Ok(self.generate_inner(chunk_x, chunk_z))
    }

    fn generate_inner(&mut self, chunk_x: i32, chunk_z: i32) -> GeneratedChunk {
        let mut states = vec![BLOCK_STATE_AIR; SECTION_COUNT * 4096];
        let settings = self.shared.settings;
        let bottom = settings.noise_min_y.max(MIN_Y);
        let top = (settings.noise_min_y + settings.noise_height).min(MIN_Y + WORLD_HEIGHT as i32);
        self.scratch.set_chunk(chunk_x, chunk_z);
        let program = &self.shared.program;
        let density = self.shared.final_density;
        for local_z in 0..16 {
            for local_x in 0..16 {
                let x = chunk_x * 16 + local_x;
                let z = chunk_z * 16 + local_z;
                for y in bottom..top {
                    let state = if self.scratch.sample(program, density, x, y, z) > 0.0 {
                        settings.default_block
                    } else if y < settings.sea_level {
                        settings.default_fluid
                    } else {
                        BLOCK_STATE_AIR
                    };
                    if state != BLOCK_STATE_AIR {
                        states[index(local_x, y, local_z)] = state;
                    }
                }
            }
        }
        let sea = settings.sea_level.max(bottom);
        let biomes: [String; 16] = std::array::from_fn(|cell| {
            let x = chunk_x * 16 + (cell % 4) as i32 * 4;
            let z = chunk_z * 16 + (cell / 4) as i32 * 4;
            self.biome_at(x, sea, z).to_owned()
        });
        let shared = &self.shared;
        let mut world = NoiseChunkWorld {
            min_x: chunk_x * 16,
            min_z: chunk_z * 16,
            min_y: bottom,
            max_y: top - 1,
            states: &mut states,
            biomes: &biomes,
            shared,
            scratch: RefCell::new(&mut self.scratch),
        };
        shared.surface.build_surface(&shared.rule, &mut world);
        GeneratedChunk {
            block_states: states,
            biomes,
        }
    }

    /// Bioma de una posición de bloque según la fuente de biomas de la dimensión.
    pub fn biome_at(&mut self, x: i32, y: i32, z: i32) -> &'static str {
        let dimension = self.dimension;
        let program = &self.shared.program;
        let temperature = self.shared.temperature;
        let vegetation = self.shared.vegetation;
        let erosion = self.shared.erosion;
        let scratch = &mut self.scratch;
        match dimension {
            Dimension::End => end_islands::end_biome(x, y, z, |bx, by, bz| {
                scratch.sample(program, erosion, bx, by, bz)
            }),
            _ => {
                let temperature = quantize(scratch.sample(program, temperature, x, y, z));
                let humidity = quantize(scratch.sample(program, vegetation, x, y, z));
                nether_biome(temperature, humidity)
            }
        }
    }
}

/// Calcula la altura de superficie (`y_suelo + 1`) y el bioma del End en `(x, z)`
/// sin generar un chunk entero (para comprobar inicios de `end_city`).
pub fn end_column_surface(data_root: &Path, seed: i64, x: i32, z: i32) -> Option<(i32, &'static str)> {
    let shared = {
        let mut templates = TEMPLATES.lock().unwrap_or_else(PoisonError::into_inner);
        let found = templates
            .iter()
            .position(|t| t.root == data_root && t.seed == seed && t.dimension == Dimension::End);
        let entry = match found {
            Some(index) => &templates[index],
            None => {
                templates.push(template(data_root, seed, Dimension::End).ok()?);
                templates.last().expect("recién insertada")
            }
        };
        Arc::clone(&entry.shared)
    };
    let mut scratch = DensityScratch::new(&shared.program);
    let bottom = shared.settings.noise_min_y.max(MIN_Y);
    let top = (shared.settings.noise_min_y + shared.settings.noise_height).min(MIN_Y + WORLD_HEIGHT as i32);
    scratch.set_chunk(x.div_euclid(16), z.div_euclid(16));
    let biome = end_islands::end_biome(x, shared.settings.sea_level.max(bottom), z, |bx, by, bz| {
        scratch.sample(&shared.program, shared.erosion, bx, by, bz)
    });
    let mut surface_y = bottom;
    for y in (bottom..top).rev() {
        if scratch.sample(&shared.program, shared.final_density, x, y, z) > 0.0 {
            surface_y = y + 1;
            break;
        }
    }
    Some((surface_y, biome))
}
include!("noise_gen/index_to_el_end_tiene_la.rs");
