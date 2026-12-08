//! La etapa de decoración de un chunk (`ChunkGenerator.applyBiomeDecoration`).
//!
//! Orden de vanilla: las características de todos los biomes posibles de la dimensión se
//! ordenan una vez por paso con `FeatureSorter.buildFeaturesPerStep` (un orden
//! topológico que respeta el orden de cada bioma). Para cada chunk se siembra
//! `setDecorationSeed(semilla, x, z)` y, paso a paso, cada característica de los biomas
//! de los 3×3 chunks se coloca con `setFeatureSeed(semilla de decoración, índice, paso)`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::blocks::BlockRegistry;
use super::features::place_placed;
use super::library::Library;
use super::model::{Ctx, PlacedFeature};
use super::random::WorldgenRandom;
use super::region::Region;

/// Las características de un paso, ya ordenadas, con su índice.
#[derive(Debug, Default)]
struct StepFeatures {
    features: Vec<Arc<PlacedFeature>>,
    index: HashMap<String, usize>,
}

/// El decorador de una dimensión.
#[derive(Debug)]
pub struct Decorator {
    data_root: PathBuf,
    library: Library,
    steps: Vec<StepFeatures>,
    seed: i64,
    min_y: i32,
    height: i32,
}

/// `FeatureSorter.buildFeaturesPerStep`. `sources` son las listas por paso de cada
/// bioma, en el orden de los biomas posibles de la dimensión.
pub fn sort_features(sources: &[Vec<Vec<String>>]) -> Vec<Vec<String>> {
    // Nodo: (paso, índice de primera aparición). El índice es global por característica.
    let mut feature_index: HashMap<String, usize> = HashMap::new();
    let mut names: HashMap<(usize, usize), String> = HashMap::new();
    let mut edges: BTreeMap<(usize, usize), BTreeSet<(usize, usize)>> = BTreeMap::new();
    let mut max_step = 0;
    for source in sources {
        max_step = max_step.max(source.len());
        let mut list = Vec::new();
        for (step, features) in source.iter().enumerate() {
            for feature in features {
                let next = feature_index.len();
                let index = *feature_index.entry(feature.clone()).or_insert(next);
                names.insert((step, index), feature.clone());
                list.push((step, index));
            }
        }
        for (i, node) in list.iter().enumerate() {
            let entry = edges.entry(*node).or_default();
            if let Some(next) = list.get(i + 1) {
                entry.insert(*next);
            }
        }
    }
    let mut discovered = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    let mut sorted = Vec::new();
    let keys: Vec<(usize, usize)> = edges.keys().copied().collect();
    for node in keys {
        if !discovered.contains(&node) {
            // Un ciclo (data pack roto) se ignora: vanilla se niega a arrancar.
            depth_first(&edges, &mut discovered, &mut visiting, &mut sorted, node);
            visiting.clear();
        }
    }
    sorted.reverse();
    (0..max_step)
        .map(|step| {
            sorted
                .iter()
                .filter(|node| node.0 == step)
                .filter_map(|node| names.get(node).cloned())
                .collect()
        })
        .collect()
}

/// `Graph.depthFirstSearch`: devuelve `true` si encuentra un ciclo.
fn depth_first(
    edges: &BTreeMap<(usize, usize), BTreeSet<(usize, usize)>>,
    discovered: &mut BTreeSet<(usize, usize)>,
    visiting: &mut BTreeSet<(usize, usize)>,
    out: &mut Vec<(usize, usize)>,
    current: (usize, usize),
) -> bool {
    if discovered.contains(&current) {
        return false;
    }
    if !visiting.insert(current) {
        return true;
    }
    if let Some(next) = edges.get(&current) {
        for &node in next {
            if depth_first(edges, discovered, visiting, out, node) {
                return true;
            }
        }
    }
    visiting.remove(&current);
    discovered.insert(current);
    out.push(current);
    false
}

/// Los biomas posibles del overworld en el orden de su lista de parámetros
/// (`MultiNoiseBiomeSource.possibleBiomes`).
pub fn overworld_biomes(data_root: &Path) -> Vec<String> {
    let path = data_root.join("worldgen/biome_parameters/overworld.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for entry in value
        .get("biomes")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(name) = entry.get("biome").and_then(serde_json::Value::as_str) {
            if !out.iter().any(|known| known == name) {
                out.push(name.to_owned());
            }
        }
    }
    out
}

impl Decorator {
    /// Carga la decoración de los biomas `biomes` (en el orden de la dimensión).
    pub fn new(
        data_root: &Path,
        blocks: Arc<BlockRegistry>,
        seed: i64,
        biomes: &[String],
        min_y: i32,
        height: i32,
        sea_level: i32,
    ) -> Self {
        let library = Library::load(data_root, blocks, biomes, sea_level);
        let sources: Vec<Vec<Vec<String>>> = biomes
            .iter()
            .filter_map(|name| library.biome(name).map(|info| info.steps.clone()))
            .collect();
        let steps = sort_features(&sources)
            .into_iter()
            .map(|ids| {
                let features: Vec<Arc<PlacedFeature>> = ids
                    .iter()
                    .filter_map(|id| library.placed(id).cloned())
                    .collect();
                let index = features
                    .iter()
                    .enumerate()
                    .map(|(i, feature)| (feature.id.clone(), i))
                    .collect();
                StepFeatures { features, index }
            })
            .collect();
        Self {
            data_root: data_root.to_path_buf(),
            library,
            steps,
            seed,
            min_y,
            height,
        }
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn min_y(&self) -> i32 {
        self.min_y
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// Decora el chunk del centro de la zona.
    pub fn decorate(&self, region: &mut Region<'_>) {
        let center = region.center();
        let origin = (center.0 * 16, self.min_y, center.1 * 16);
        let mut random = WorldgenRandom::new(0);
        let decoration_seed = random.set_decoration_seed(self.seed, origin.0, origin.2);
        let present: Vec<String> = region
            .biomes_present()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if present.iter().any(|biome| {
            matches!(
                biome.as_str(),
                "minecraft:the_end"
                    | "minecraft:end_highlands"
                    | "minecraft:end_midlands"
                    | "minecraft:small_end_islands"
                    | "minecraft:end_barrens"
            )
        }) {
            super::end_city::decorate_end_cities(
                &self.data_root,
                self.seed,
                self.library.blocks(),
                region,
            );
        }
        for (step_index, step) in self.steps.iter().enumerate() {
            let mut indices: Vec<usize> = Vec::new();
            let mut seen = HashSet::new();
            for biome in &present {
                let Some(info) = self.library.biome(biome) else {
                    continue;
                };
                for id in info.steps.get(step_index).into_iter().flatten() {
                    if let Some(&index) = step.index.get(id) {
                        if seen.insert(index) {
                            indices.push(index);
                        }
                    }
                }
            }
            indices.sort_unstable();
            for index in indices {
                random.set_feature_seed(decoration_seed, index as i32, step_index as i32);
                let mut ctx = Ctx {
                    region: &mut *region,
                    blocks: self.library.blocks(),
                    random: &mut random,
                    library: &self.library,
                    seed: self.seed,
                };
                place_placed(&mut ctx, &step.features[index], origin, true);
            }
        }
    }
}

type DecoratorKey = (PathBuf, i64, String);

/// Decoradores ya cargados, por datos, semilla y dimensión: cargar uno lee cientos de
/// archivos, así que se comparte entre conexiones.
static DECORATORS: Mutex<Vec<(DecoratorKey, Arc<Decorator>)>> = Mutex::new(Vec::new());
static REGISTRIES: Mutex<Vec<(PathBuf, Arc<BlockRegistry>)>> = Mutex::new(Vec::new());

/// El registro de bloques y tags de una carpeta de datos, compartido.
pub fn block_registry(data_root: &Path) -> Result<Arc<BlockRegistry>, String> {
    let mut registries = REGISTRIES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, found)) = registries.iter().find(|(root, _)| root == data_root) {
        return Ok(found.clone());
    }
    let registry = Arc::new(BlockRegistry::load(data_root)?);
    registries.push((data_root.to_path_buf(), registry.clone()));
    Ok(registry)
}

/// El decorador de una dimensión (`dimension` es su clave: `minecraft:overworld`...).
#[allow(clippy::too_many_arguments)]
pub fn shared_decorator(
    data_root: &Path,
    seed: i64,
    dimension: &str,
    biomes: &[String],
    min_y: i32,
    height: i32,
    sea_level: i32,
) -> Result<Arc<Decorator>, String> {
    let key = (data_root.to_path_buf(), seed, dimension.to_owned());
    {
        let decorators = DECORATORS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, found)) = decorators.iter().find(|(known, _)| *known == key) {
            return Ok(found.clone());
        }
    }
    let blocks = block_registry(data_root)?;
    let decorator = Arc::new(Decorator::new(
        data_root, blocks, seed, biomes, min_y, height, sea_level,
    ));
    let mut decorators = DECORATORS.lock().unwrap_or_else(PoisonError::into_inner);
    decorators.push((key, decorator.clone()));
    Ok(decorator)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn el_orden_respeta_cada_bioma() {
        // Dos biomas: [a, b] y [a, c, b] en el paso 0. b va después de c.
        let sources = vec![vec![ids(&["a", "b"])], vec![ids(&["a", "c", "b"])]];
        let sorted = sort_features(&sources);
        assert_eq!(sorted[0], ids(&["a", "c", "b"]));
    }

    #[test]
    fn los_pasos_se_separan() {
        let sources = vec![vec![ids(&["lago"]), ids(&["mena"])]];
        let sorted = sort_features(&sources);
        assert_eq!(sorted, vec![ids(&["lago"]), ids(&["mena"])]);
    }
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use crate::domain::flat_world::{MIN_Y, WORLD_HEIGHT};

    #[test]
    fn un_roble_crece_sobre_hierba() {
        let Some(root) = super::super::tests::data_root() else {
            return;
        };
        let blocks = block_registry(&root).expect("registro");
        let biomes = vec!["minecraft:forest".to_owned()];
        let decorator = Decorator::new(
            &root,
            blocks.clone(),
            1,
            &biomes,
            MIN_Y,
            WORLD_HEIGHT as i32,
            63,
        );
        let grass = blocks
            .default_state("minecraft:grass_block")
            .expect("hierba");
        let mut arrays: Vec<Vec<u16>> = (0..9).map(|_| vec![0u16; WORLD_HEIGHT * 256]).collect();
        for array in arrays.iter_mut() {
            for column in 0..256 {
                for y in 0..(64 - MIN_Y) as usize {
                    array[y * 256 + column] = 1;
                }
                array[(64 - MIN_Y) as usize * 256 + column] = grass as u16;
            }
        }
        let names: [String; 16] = std::array::from_fn(|_| "minecraft:forest".to_owned());
        let mut region = Region::new((0, 0), MIN_Y, WORLD_HEIGHT as i32);
        for (slot, array) in arrays.iter_mut().enumerate() {
            region.attach(
                ((slot % 3) as i32 - 1, (slot / 3) as i32 - 1),
                array,
                &names,
            );
        }
        let oak = decorator
            .library()
            .placed("minecraft:oak_bees_0002_leaf_litter")
            .expect("roble")
            .clone();
        let mut random = WorldgenRandom::new(5);
        let mut ctx = Ctx {
            region: &mut region,
            blocks: &blocks,
            random: &mut random,
            library: decorator.library(),
            seed: 1,
        };
        let sapling = blocks
            .default_state("minecraft:oak_sapling")
            .expect("retoño");
        assert!(
            ctx.can_survive(sapling, 8, 65, 8),
            "un retoño sobrevive sobre hierba"
        );
        let placed = place_placed(&mut ctx, &oak, (8, 65, 8), false);
        assert!(placed, "el roble no se colocó");
        assert!(blocks.is(region.get(8, 65, 8), "minecraft:oak_log"));
    }
}
