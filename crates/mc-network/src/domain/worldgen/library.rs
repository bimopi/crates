//! Carga de la decoración del data pack: características (`worldgen/feature`),
//! características colocadas (`worldgen/placed_feature`), proveedores de estado con
//! nombre (`worldgen/block_state_provider`) y la parte de los biomas que la decoración
//! usa (listas de características por paso y clima).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::blocks::BlockRegistry;
use super::features::{Feature, GeodeConfig};
use super::model::{
    parse_state, BlockPredicate, BlockSet, Ctx, IntProvider, PlacedFeature, Placement, RuleTest,
    StateProvider,
};
use super::trees::TreeConfig;

/// Lo que la decoración necesita de un bioma.
#[derive(Debug, Clone, Default)]
pub struct BiomeInfo {
    /// Ids de características colocadas por paso de generación (11 en vanilla).
    pub steps: Vec<Vec<String>>,
    pub features: HashSet<String>,
    pub temperature: f32,
    pub frozen: bool,
    pub has_precipitation: bool,
}

/// El data pack de decoración ya leído.
pub struct Library {
    blocks: Arc<BlockRegistry>,
    placed: HashMap<String, Arc<PlacedFeature>>,
    biomes: HashMap<String, BiomeInfo>,
    sea_level: i32,
    /// Tipos de característica sin portar, con cuántas veces aparecen.
    pub unsupported: HashMap<String, usize>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("placed", &self.placed.len())
            .field("biomes", &self.biomes.len())
            .finish()
    }
}

fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Ruta de un recurso con nombre (`minecraft:trees_plains` → `<dir>/trees_plains.json`).
fn resource_path(dir: &Path, id: &str) -> PathBuf {
    let path = id.split_once(':').map_or(id, |(_, path)| path);
    dir.join(format!("{path}.json"))
}

/// Construye la biblioteca resolviendo las referencias por nombre con memoria.
struct Loader<'a> {
    root: PathBuf,
    blocks: &'a BlockRegistry,
    features: HashMap<String, Arc<Feature>>,
    placed: HashMap<String, Arc<PlacedFeature>>,
    providers: HashMap<String, Option<StateProvider>>,
    unsupported: HashMap<String, usize>,
    /// Pila de lo que se está resolviendo, para cortar ciclos de un data pack roto.
    resolving: Vec<String>,
}

impl Loader<'_> {
    fn worldgen(&self, kind: &str) -> PathBuf {
        self.root.join("worldgen").join(kind)
    }

    fn placed_by_id(&mut self, id: &str) -> Arc<PlacedFeature> {
        let id = super::blocks::qualified(id);
        if let Some(found) = self.placed.get(&id) {
            return found.clone();
        }
        let key = format!("placed {id}");
        if self.resolving.contains(&key) {
            return Arc::new(empty_placed(&id));
        }
        self.resolving.push(key);
        let placed = match read_json(&resource_path(&self.worldgen("placed_feature"), &id)) {
            Some(value) => self.placed_inline(&value, &id),
            None => empty_placed(&id),
        };
        self.resolving.pop();
        let placed = Arc::new(placed);
        self.placed.insert(id, placed.clone());
        placed
    }

    fn placed_holder(&mut self, value: &Value) -> Arc<PlacedFeature> {
        match value {
            Value::String(id) => self.placed_by_id(id),
            other => Arc::new(self.placed_inline(other, "(en línea)")),
        }
    }

    fn placed_inline(&mut self, value: &Value, id: &str) -> PlacedFeature {
        let feature = self.feature_holder(value.get("feature").unwrap_or(&Value::Null));
        let placement = value
            .get("placement")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|modifier| Placement::parse(modifier, self.blocks))
            .collect();
        PlacedFeature {
            id: id.to_owned(),
            feature,
            placement,
        }
    }

    fn feature_holder(&mut self, value: &Value) -> Arc<Feature> {
        match value {
            Value::String(id) => {
                let id = super::blocks::qualified(id);
                if let Some(found) = self.features.get(&id) {
                    return found.clone();
                }
                let key = format!("feature {id}");
                if self.resolving.contains(&key) {
                    return Arc::new(Feature::Unsupported("ciclo".to_owned()));
                }
                self.resolving.push(key);
                let feature = match read_json(&resource_path(&self.worldgen("feature"), &id)) {
                    Some(value) => self.feature_inline(&value),
                    None => Feature::Unsupported(format!("no existe {id}")),
                };
                self.resolving.pop();
                let feature = Arc::new(feature);
                self.features.insert(id, feature.clone());
                feature
            }
            other => Arc::new(self.feature_inline(other)),
        }
    }

    fn provider(&mut self, value: &Value) -> Option<StateProvider> {
        let blocks = self.blocks;
        match value {
            Value::String(id) => {
                let key = super::blocks::qualified(id);
                if let Some(found) = self.providers.get(&key) {
                    return found.clone();
                }
                let path = resource_path(&self.worldgen("block_state_provider"), &key);
                let provider = match read_json(&path) {
                    Some(value) => self.provider(&value),
                    None => blocks.default_state(id).map(StateProvider::Simple),
                };
                self.providers.insert(key, provider.clone());
                provider
            }
            Value::Object(object) => {
                let Some(kind) = object.get("type").and_then(Value::as_str) else {
                    return parse_state(value, blocks).map(StateProvider::Simple);
                };
                let states = |key: &str| -> Vec<i32> {
                    object
                        .get(key)
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|state| parse_state(state, blocks))
                        .collect()
                };
                match kind.trim_start_matches("minecraft:") {
                    "simple_state_provider" => {
                        parse_state(object.get("state")?, blocks).map(StateProvider::Simple)
                    }
                    "rotated" | "rotated_block_provider" => {
                        parse_state(object.get("state")?, blocks).map(StateProvider::Rotated)
                    }
                    "weighted" | "weighted_state_provider" => {
                        let entries: Vec<(i32, i32)> = object
                            .get("entries")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(|entry| {
                                let state = parse_state(entry.get("data")?, blocks)?;
                                Some((state, entry.get("weight")?.as_i64()? as i32))
                            })
                            .collect();
                        (!entries.is_empty()).then_some(StateProvider::Weighted(entries))
                    }
                    "randomized_int" | "randomized_int_state_provider" => {
                        let source = self.provider(object.get("source")?)?;
                        Some(StateProvider::RandomizedInt(
                            Box::new(source),
                            object.get("property")?.as_str()?.to_owned(),
                            IntProvider::parse(object.get("values")?),
                        ))
                    }
                    "rule_based" | "rule_based_state_provider" => {
                        let mut rules = Vec::new();
                        for rule in object
                            .get("rules")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            let predicate = BlockPredicate::parse(rule.get("if_true")?, blocks);
                            let then = self.provider(rule.get("then")?)?;
                            rules.push((predicate, then));
                        }
                        let fallback = object
                            .get("fallback")
                            .and_then(|fallback| self.provider(fallback))
                            .map(Box::new);
                        Some(StateProvider::RuleBased(rules, fallback))
                    }
                    "noise_threshold" | "noise_threshold_provider" => {
                        let mut all = states("low_states");
                        all.extend(
                            object
                                .get("default_state")
                                .and_then(|state| parse_state(state, blocks)),
                        );
                        all.extend(states("high_states"));
                        Some(StateProvider::Noise(all))
                    }
                    "noise" | "noise_provider" | "dual_noise" | "dual_noise_provider" => {
                        Some(StateProvider::Noise(states("states")))
                    }
                    other => {
                        *self
                            .unsupported
                            .entry(format!("proveedor {other}"))
                            .or_default() += 1;
                        None
                    }
                }
            }
            _ => None,
        }
    }

    fn placed_list(&mut self, value: Option<&Value>) -> Vec<Arc<PlacedFeature>> {
        value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|item| self.placed_holder(item))
            .collect()
    }
}

fn empty_placed(id: &str) -> PlacedFeature {
    PlacedFeature {
        id: id.to_owned(),
        feature: Arc::new(Feature::Unsupported("vacía".to_owned())),
        placement: Vec::new(),
    }
}

impl Library {
    /// Lee los biomas de `biome_names` y todo lo que su decoración usa.
    pub fn load(
        data_root: &Path,
        blocks: Arc<BlockRegistry>,
        biome_names: &[String],
        sea_level: i32,
    ) -> Self {
        let mut loader = Loader {
            root: data_root.to_path_buf(),
            blocks: &blocks,
            features: HashMap::new(),
            placed: HashMap::new(),
            providers: HashMap::new(),
            unsupported: HashMap::new(),
            resolving: Vec::new(),
        };
        let mut biomes = HashMap::new();
        for name in biome_names {
            let path = resource_path(&data_root.join("worldgen").join("biome"), name);
            let Some(value) = read_json(&path) else {
                continue;
            };
            let steps: Vec<Vec<String>> = value
                .get("features")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|step| {
                    step.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(super::blocks::qualified)
                        .collect()
                })
                .collect();
            for id in steps.iter().flatten() {
                loader.placed_by_id(id);
            }
            let features = steps.iter().flatten().cloned().collect();
            biomes.insert(
                name.clone(),
                BiomeInfo {
                    steps,
                    features,
                    temperature: value
                        .get("temperature")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.5) as f32,
                    frozen: value.get("temperature_modifier").and_then(Value::as_str)
                        == Some("frozen"),
                    has_precipitation: value
                        .get("has_precipitation")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                },
            );
        }
        let placed = std::mem::take(&mut loader.placed);
        let unsupported = std::mem::take(&mut loader.unsupported);
        Self {
            blocks,
            placed,
            biomes,
            sea_level,
            unsupported,
        }
    }

    pub fn blocks(&self) -> &BlockRegistry {
        &self.blocks
    }

    pub fn placed(&self, id: &str) -> Option<&Arc<PlacedFeature>> {
        self.placed.get(id)
    }

    pub fn biome(&self, name: &str) -> Option<&BiomeInfo> {
        self.biomes.get(name)
    }

    /// `BiomeGenerationSettings.hasFeature`.
    pub fn biome_has_feature(&self, biome: &str, placed_id: &str) -> bool {
        self.biomes
            .get(biome)
            .is_some_and(|info| info.features.contains(placed_id))
    }

    /// `Biome.getTemperature` con el ajuste por altura y el modificador helado.
    pub fn temperature(&self, biome: &str, pos: (i32, i32, i32)) -> f32 {
        let Some(info) = self.biomes.get(biome) else {
            return 0.8;
        };
        let mut temperature = info.temperature;
        if info.frozen {
            // `TemperatureModifier.FROZEN`: bolsas templadas dentro del océano helado.
            let frozen =
                super::noise::smooth3(f64::from(pos.0) * 0.05, 0.0, f64::from(pos.2) * 0.05, 3456)
                    * 7.0;
            let info_noise =
                super::noise::biome_info(f64::from(pos.0) * 0.2, f64::from(pos.2) * 0.2);
            if frozen + info_noise < 0.3
                && super::noise::biome_info(f64::from(pos.0) * 0.09, f64::from(pos.2) * 0.09) < 0.8
            {
                temperature = 0.2;
            }
        }
        let snow_level = self.sea_level + 17;
        if pos.1 > snow_level {
            let noise =
                super::noise::smooth3(f64::from(pos.0) / 8.0, 0.0, f64::from(pos.2) / 8.0, 1234)
                    as f32
                    * 8.0;
            temperature - (noise + pos.1 as f32 - snow_level as f32) * 0.05 / 40.0
        } else {
            temperature
        }
    }

    /// `Biome.shouldFreeze(level, pos, false)`: agua de fuente donde hace frío.
    pub fn should_freeze(&self, ctx: &Ctx<'_, '_>, pos: (i32, i32, i32)) -> bool {
        let biome = ctx.region.biome(pos.0, pos.2);
        if self.temperature(biome, pos) >= 0.15 || ctx.region.outside_build_height(pos.1) {
            return false;
        }
        let state = ctx.get(pos.0, pos.1, pos.2);
        ctx.blocks.is(state, "minecraft:water") && ctx.blocks.property(state, "level") == Some("0")
    }

    /// `Biome.shouldSnow`: nieve donde nieva, sobre algo que la aguante.
    pub fn should_snow(&self, ctx: &Ctx<'_, '_>, pos: (i32, i32, i32)) -> bool {
        let biome = ctx.region.biome(pos.0, pos.2);
        let precipitation = self
            .biomes
            .get(biome)
            .is_some_and(|info| info.has_precipitation);
        if !precipitation
            || self.temperature(biome, pos) >= 0.15
            || ctx.region.outside_build_height(pos.1)
        {
            return false;
        }
        let state = ctx.get(pos.0, pos.1, pos.2);
        let snow = ctx.blocks.default_state("minecraft:snow").unwrap_or(0);
        (ctx.is_air(state) || ctx.blocks.is(state, "minecraft:snow"))
            && ctx.can_survive(snow, pos.0, pos.1, pos.2)
    }
}
include!("library/feature_inline_to_geode.rs");
