//! Generador de ruido genérico para el Nether y el End.
//!
//! Es `NoiseBasedChunkGenerator` con los ajustes de cada dimensión
//! (`noise_settings/nether.json` y `end.json`): la densidad final pone el bloque por
//! defecto (roca del Nether, piedra del End) donde es positiva, el fluido por defecto
//! (lava en el Nether, aire en el End) llena lo que queda bajo el nivel del mar, y las
//! reglas de superficie (`material_rule/nether` y `end`) ponen la roca madre del suelo
//! y del techo, la arena de almas, el basalto, el nylium...
//!
//! Los dos ajustes tienen los acuíferos y las vetas apagados, así que el fluido es el
//! global (`Aquifer.createDisabled`): `y < sea_level` lleva el fluido por defecto.
//!
//! Diferencia con vanilla: estos ajustes piden `legacy_random_source`, la semilla de
//! sus ruidos sale del LCG de Java y no de Xoroshiro. `VanillaWorldgen` solo sabe
//! sembrar con Xoroshiro, así que la forma del terreno es la del Nether y del End pero
//! no la misma que daría vanilla con la misma semilla. Las islas exteriores del End
//! (`end_outer_islands`) sí usan el LCG exacto (`end_islands`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::super::flat_world::{BLOCK_STATE_AIR, MIN_Y, SECTION_COUNT, WORLD_HEIGHT};
use super::super::vanilla_biomes::{quantize, ClimateSampler};
use super::super::vanilla_chunk::GeneratedChunk;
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
    worldgen: VanillaWorldgen,
    blocks: Arc<BlockStates>,
    rule: Rule,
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

fn read_settings(root: &Path, dimension: Dimension, blocks: &BlockStates) -> Result<Settings, String> {
    let path = root.join(format!("worldgen/noise_settings/{}.json", dimension.noise_settings()));
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let state = |field: &str| -> Result<i32, String> {
        let entry = value.get(field).ok_or_else(|| format!("ajuste sin {field}"))?;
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
    let worldgen = VanillaWorldgen::load(root, seed)?;
    let blocks = Arc::new(BlockStates::load(&root.join("blocks.json"))?);
    let rule = SurfaceRules::load(root, dimension.noise_settings(), &blocks, &worldgen)?.rule;
    let settings = read_settings(root, dimension, &blocks)?;
    Ok(Template {
        root: root.to_path_buf(),
        seed,
        dimension,
        worldgen,
        blocks,
        rule,
        settings,
    })
}

/// Generador de chunks del Nether o del End.
pub struct NoiseDimensionGen {
    dimension: Dimension,
    seed: i64,
    worldgen: Arc<VanillaWorldgen>,
    router: Arc<Router>,
    sampler: ClimateSampler,
    surface: SurfaceSystem,
    rule: Rule,
    settings: Settings,
}

impl NoiseDimensionGen {
    /// Carga (o copia de la plantilla) el generador de una dimensión que no es el
    /// overworld.
    pub fn new(root: &Path, seed: i64, dimension: Dimension) -> Result<Self, String> {
        if dimension == Dimension::Overworld {
            return Err("el overworld usa VanillaChunkGen".to_owned());
        }
        let (worldgen, blocks, rule, settings) = {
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
            (
                Arc::new(entry.worldgen.blank_copy()),
                Arc::clone(&entry.blocks),
                entry.rule.clone(),
                entry.settings,
            )
        };
        let router = Arc::new(Router::build(&worldgen, dimension.noise_settings())?);
        let sampler = ClimateSampler::new(router.clone());
        let max_y = settings.noise_min_y + settings.noise_height - 1;
        let surface = SurfaceSystem::new(&worldgen, &blocks, settings.noise_min_y, max_y, settings.sea_level)?;
        Ok(Self {
            dimension,
            seed,
            worldgen,
            router,
            sampler,
            surface,
            rule,
            settings,
        })
    }

    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    /// Vacía la memoización por bloque entre chunks.
    pub fn clear_caches(&self) {
        self.worldgen.clear_caches();
    }

    /// Bloques y biomas de un chunk. Misma semilla y coordenadas, mismo chunk.
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> Result<GeneratedChunk, String> {
        end_islands::with_seed(self.seed, || Ok(self.generate_inner(chunk_x, chunk_z)))
    }

    fn generate_inner(&mut self, chunk_x: i32, chunk_z: i32) -> GeneratedChunk {
        let mut states = vec![BLOCK_STATE_AIR; SECTION_COUNT * 4096];
        let settings = self.settings;
        let bottom = settings.noise_min_y.max(MIN_Y);
        let top = (settings.noise_min_y + settings.noise_height).min(MIN_Y + WORLD_HEIGHT as i32);
        let density: &Density = &self.router.final_density;
        for local_z in 0..16 {
            for local_x in 0..16 {
                let x = chunk_x * 16 + local_x;
                let z = chunk_z * 16 + local_z;
                for y in bottom..top {
                    let state = if self.worldgen.eval(density, x, y, z) > 0.0 {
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
        let biomes: [String; 16] = std::array::from_fn(|cell| {
            let x = chunk_x * 16 + (cell % 4) as i32 * 4;
            let z = chunk_z * 16 + (cell / 4) as i32 * 4;
            self.biome_at(x, settings.sea_level.max(bottom), z).to_owned()
        });
        let mut world = NoiseChunkWorld {
            min_x: chunk_x * 16,
            min_z: chunk_z * 16,
            min_y: bottom,
            max_y: top - 1,
            states: &mut states,
            biomes: &biomes,
            worldgen: &self.worldgen,
        };
        self.surface.build_surface(&self.rule, &mut world);
        GeneratedChunk {
            block_states: states,
            biomes,
        }
    }

    /// Bioma de una posición de bloque según la fuente de biomas de la dimensión.
    pub fn biome_at(&self, x: i32, y: i32, z: i32) -> &'static str {
        match self.dimension {
            Dimension::End => end_islands::end_biome(x, y, z, |bx, by, bz| self.router.sample("erosion", bx, by, bz)),
            _ => {
                let target = self.sampler.target_at(x, y, z);
                nether_biome(target.temperature, target.humidity)
            }
        }
    }
}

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
    worldgen: &'a VanillaWorldgen,
}

impl NoiseChunkWorld<'_> {
    fn local(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let local_x = x - self.min_x;
        let local_z = z - self.min_z;
        if (0..16).contains(&local_x) && (0..16).contains(&local_z) && (MIN_Y..MIN_Y + WORLD_HEIGHT as i32).contains(&y) {
            Some(index(local_x, y, local_z))
        } else {
            None
        }
    }
}

impl SurfaceWorld for NoiseChunkWorld<'_> {
    fn density(&self, density: &Density, x: i32, y: i32, z: i32) -> f32 {
        self.worldgen.eval(density, x, y, z)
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
        self.local(x, y, z).map_or(BLOCK_STATE_AIR, |index| self.states[index])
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
        assert_eq!(nether_biome(0, quantize(-0.6)), "minecraft:soul_sand_valley");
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
        assert!(states[..index(0, 0, 0)].iter().all(|&s| s == BLOCK_STATE_AIR));
        assert!(states[index(0, 128, 0)..].iter().all(|&s| s == BLOCK_STATE_AIR));
        assert!(chunk.biomes.iter().all(|biome| NETHER_BIOMES.contains(&biome.as_str())));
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
        assert!(count(&center.block_states, end_stone) > 1000, "la isla central");
        assert!(center.biomes.iter().all(|biome| biome == "minecraft:the_end"));
        generator.clear_caches();
        // Entre la isla central y las exteriores no hay nada.
        let void = generator.generate(40, 0).expect("chunk");
        assert_eq!(count(&void.block_states, end_stone), 0);
    }
}
