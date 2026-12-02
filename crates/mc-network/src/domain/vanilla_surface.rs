//! Reglas de superficie de vanilla 26.3. Port de `MaterialRules`, `MaterialSystem`,
//! `MaterialRuleContext` y sus condiciones y reglas. Reescriben la columna que genera la
//! densidad (`final_density`) para dar hierba, arena, nieve, terracota y demás.
//!
//! Las reglas y las condiciones son dos registros con referencias por nombre, que se
//! resuelven al cargar. Los estados de bloque se resuelven con el registro del data pack.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use super::vanilla_density::Density;
use super::vanilla_noise::NormalNoise;
use super::vanilla_random::{XoroshiroPositionalFactory, XoroshiroRandomSource};
use super::vanilla_worldgen::VanillaWorldgen;

/// `Mth.map`: lleva `value` de `[min, max]` a `[new_min, new_max]`.
fn map(value: f64, min: f64, max: f64, new_min: f64, new_max: f64) -> f64 {
    new_min + (value - min) / (max - min) * (new_max - new_min)
}

/// `DimensionType.WAY_BELOW_MIN_Y`, el fondo del mundo del techo de piedra.
const WAY_BELOW_MIN_Y: i32 = -2_000_000_000;

// ---------------------------------------------------------------------------
// Estados de bloque
// ---------------------------------------------------------------------------

/// Las propiedades de un estado de bloque, con su id.
type StateEntry = (HashMap<String, String>, i32);

/// Resuelve `minecraft:block[prop=value]` a su id de estado, con el registro del data pack.
pub struct BlockStates {
    /// Por nombre de bloque: la lista de estados con sus propiedades y su id.
    blocks: HashMap<String, Vec<StateEntry>>,
    /// El estado por defecto de cada bloque.
    defaults: HashMap<String, i32>,
}

impl BlockStates {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| error.to_string())?;
        let object = value.as_object().ok_or("blocks.json no es un objeto")?;
        let mut blocks = HashMap::new();
        let mut defaults = HashMap::new();
        for (name, entry) in object {
            let Some(states) = entry.get("states").and_then(serde_json::Value::as_array) else {
                continue;
            };
            let mut list = Vec::with_capacity(states.len());
            for state in states {
                let id = state
                    .get("id")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or("estado sin id")? as i32;
                let mut props = HashMap::new();
                if let Some(properties) = state
                    .get("properties")
                    .and_then(serde_json::Value::as_object)
                {
                    for (key, value) in properties {
                        if let Some(text) = value.as_str() {
                            props.insert(key.clone(), text.to_owned());
                        }
                    }
                }
                if state.get("default").and_then(serde_json::Value::as_bool) == Some(true) {
                    defaults.insert(name.clone(), id);
                }
                list.push((props, id));
            }
            blocks.insert(name.clone(), list);
        }
        Ok(Self { blocks, defaults })
    }

    /// Resuelve una referencia de estado: `minecraft:stone` o `minecraft:grass_block[snowy=false]`.
    pub fn resolve(&self, spec: &str) -> Result<i32, String> {
        let (name, props) = match spec.split_once('[') {
            Some((name, rest)) => {
                let inner = rest.trim_end_matches(']');
                let mut props = HashMap::new();
                for pair in inner.split(',') {
                    if let Some((key, value)) = pair.split_once('=') {
                        props.insert(key.trim().to_owned(), value.trim().to_owned());
                    }
                }
                (name.trim(), props)
            }
            None => (spec.trim(), HashMap::new()),
        };
        if props.is_empty() {
            if let Some(default) = self.defaults.get(name) {
                return Ok(*default);
            }
        }
        let states = self
            .blocks
            .get(name)
            .ok_or_else(|| format!("bloque desconocido: {name}"))?;
        for (candidate, id) in states {
            if props
                .iter()
                .all(|(key, value)| candidate.get(key) == Some(value))
            {
                return Ok(*id);
            }
        }
        self.defaults
            .get(name)
            .copied()
            .ok_or_else(|| format!("sin estado para {spec}"))
    }
}

// ---------------------------------------------------------------------------
// Árbol de reglas y condiciones
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerticalAnchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
}

impl VerticalAnchor {
    fn resolve(self, min_y: i32, max_y: i32) -> i32 {
        match self {
            VerticalAnchor::Absolute(y) => y,
            VerticalAnchor::AboveBottom(offset) => min_y + offset,
            VerticalAnchor::BelowTop(offset) => max_y - 1 - offset,
        }
    }

    fn parse(value: &serde_json::Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("ancla sin objeto")?;
        if let Some(y) = object.get("absolute").and_then(serde_json::Value::as_i64) {
            return Ok(VerticalAnchor::Absolute(y as i32));
        }
        if let Some(y) = object
            .get("above_bottom")
            .and_then(serde_json::Value::as_i64)
        {
            return Ok(VerticalAnchor::AboveBottom(y as i32));
        }
        if let Some(y) = object.get("below_top").and_then(serde_json::Value::as_i64) {
            return Ok(VerticalAnchor::BelowTop(y as i32));
        }
        Err("ancla desconocida".to_owned())
    }
}

/// Una condición de superficie, ya resuelta.
#[derive(Debug, Clone)]
pub enum Condition {
    AbovePreliminarySurface,
    Biome(Vec<String>),
    Hole,
    Steep,
    NoiseThreshold {
        noise: String,
        /// El ruido ya creado: buscarlo por nombre en cada bloque era una comparación
        /// de cadenas por ruido del mundo.
        sampler: Arc<NormalNoise>,
        min: f64,
        max: f64,
        is_3d: bool,
    },
    Not(Box<Condition>),
    StoneDepth {
        offset: i32,
        add_surface_depth: bool,
        secondary_depth_range: i32,
        ceiling: bool,
    },
    Water {
        offset: i32,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
    YAbove {
        anchor: VerticalAnchor,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
    VerticalGradient {
        random: XoroshiroPositionalFactory,
        true_at_and_below: VerticalAnchor,
        false_at_and_above: VerticalAnchor,
    },
}

/// Una regla de superficie, ya resuelta.
#[derive(Debug, Clone)]
pub enum Rule {
    Block(i32),
    Condition {
        condition: Condition,
        then_run: Box<Rule>,
    },
    Sequence(Vec<Rule>),
    Bandlands,
    OreVein {
        ore_block: i32,
        raw_ore_block: i32,
        filler_block: i32,
        raw_ore_chance: f32,
        density: Arc<Density>,
        richness: Arc<Density>,
        filler_gap: Arc<Density>,
    },
}

/// Sin resolver: una referencia por nombre, o el nodo con sus hijos sin resolver.
#[derive(Debug, Clone)]
enum RawRule {
    Reference(String),
    Block(String),
    Condition(RawCondition, Box<RawRule>),
    Sequence(Vec<RawRule>),
    Bandlands,
    OreVein {
        ore_block: String,
        raw_ore_block: String,
        filler_block: String,
        raw_ore_chance: f32,
        density: serde_json::Value,
        richness: serde_json::Value,
        filler_gap: serde_json::Value,
    },
}

#[derive(Debug, Clone)]
enum RawCondition {
    Reference(String),
    AbovePreliminarySurface,
    Biome(Vec<String>),
    Hole,
    Steep,
    NoiseThreshold {
        noise: String,
        min: f64,
        max: f64,
        is_3d: bool,
    },
    Not(Box<RawCondition>),
    StoneDepth {
        offset: i32,
        add_surface_depth: bool,
        secondary_depth_range: i32,
        ceiling: bool,
    },
    Water {
        offset: i32,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
    YAbove {
        anchor: VerticalAnchor,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
    VerticalGradient {
        random_name: String,
        true_at_and_below: VerticalAnchor,
        false_at_and_above: VerticalAnchor,
    },
}

fn parse_rule(value: &serde_json::Value) -> Result<RawRule, String> {
    match value {
        serde_json::Value::String(name) => Ok(RawRule::Reference(name.clone())),
        serde_json::Value::Object(object) => {
            let kind = object
                .get("type")
                .and_then(serde_json::Value::as_str)
                .ok_or("regla sin \"type\"")?
                .trim_start_matches("minecraft:");
            match kind {
                "block" => Ok(RawRule::Block(
                    object
                        .get("result_state")
                        .and_then(serde_json::Value::as_str)
                        .ok_or("block sin result_state")?
                        .to_owned(),
                )),
                "bandlands" => Ok(RawRule::Bandlands),
                "condition" => Ok(RawRule::Condition(
                    parse_condition(object.get("if_true").ok_or("condition sin if_true")?)?,
                    Box::new(parse_rule(
                        object.get("then_run").ok_or("condition sin then_run")?,
                    )?),
                )),
                "sequence" => {
                    let list = object
                        .get("sequence")
                        .and_then(serde_json::Value::as_array)
                        .ok_or("sequence sin lista")?;
                    Ok(RawRule::Sequence(
                        list.iter()
                            .map(parse_rule)
                            .collect::<Result<Vec<RawRule>, String>>()?,
                    ))
                }
                "ore_vein" => Ok(RawRule::OreVein {
                    ore_block: string_field(object, "ore_block")?,
                    raw_ore_block: string_field(object, "raw_ore_block")?,
                    filler_block: string_field(object, "filler_block")?,
                    raw_ore_chance: number_field(object, "raw_ore_chance")? as f32,
                    density: object
                        .get("density")
                        .cloned()
                        .ok_or("ore_vein sin density")?,
                    richness: object
                        .get("richness")
                        .cloned()
                        .ok_or("ore_vein sin richness")?,
                    filler_gap: object
                        .get("filler_gap")
                        .cloned()
                        .ok_or("ore_vein sin filler_gap")?,
                }),
                other => Err(format!("regla desconocida: {other}")),
            }
        }
        other => Err(format!("forma de regla no reconocida: {other}")),
    }
}

fn parse_condition(value: &serde_json::Value) -> Result<RawCondition, String> {
    match value {
        serde_json::Value::String(name) => Ok(RawCondition::Reference(name.clone())),
        serde_json::Value::Object(object) => {
            let kind = object
                .get("type")
                .and_then(serde_json::Value::as_str)
                .ok_or("condición sin \"type\"")?
                .trim_start_matches("minecraft:");
            match kind {
                "above_preliminary_surface" => Ok(RawCondition::AbovePreliminarySurface),
                "hole" => Ok(RawCondition::Hole),
                "steep" => Ok(RawCondition::Steep),
                "biome" => {
                    let names = match object.get("biome_is").ok_or("biome sin biome_is")? {
                        serde_json::Value::String(name) => vec![name.clone()],
                        serde_json::Value::Array(list) => list
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_owned)
                            .collect(),
                        other => return Err(format!("biome_is no válido: {other}")),
                    };
                    Ok(RawCondition::Biome(names))
                }
                "noise_threshold" => Ok(RawCondition::NoiseThreshold {
                    noise: string_field(object, "noise")?,
                    min: number_field(object, "min_threshold")?,
                    max: number_field(object, "max_threshold")?,
                    is_3d: object
                        .get("is_3d")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                }),
                "not" => Ok(RawCondition::Not(Box::new(parse_condition(
                    object.get("invert").ok_or("not sin invert")?,
                )?))),
                "stone_depth" => Ok(RawCondition::StoneDepth {
                    offset: int_field(object, "offset")?,
                    add_surface_depth: bool_field(object, "add_surface_depth")?,
                    secondary_depth_range: int_field(object, "secondary_depth_range")?,
                    ceiling: string_field(object, "surface_type")? == "ceiling",
                }),
                "water" => Ok(RawCondition::Water {
                    offset: int_field(object, "offset")?,
                    surface_depth_multiplier: int_field(object, "surface_depth_multiplier")?,
                    add_stone_depth: bool_field(object, "add_stone_depth")?,
                }),
                "y_above" => Ok(RawCondition::YAbove {
                    anchor: VerticalAnchor::parse(
                        object.get("anchor").ok_or("y_above sin anchor")?,
                    )?,
                    surface_depth_multiplier: int_field(object, "surface_depth_multiplier")?,
                    add_stone_depth: bool_field(object, "add_stone_depth")?,
                }),
                "vertical_gradient" => Ok(RawCondition::VerticalGradient {
                    random_name: string_field(object, "random_name")?,
                    true_at_and_below: VerticalAnchor::parse(
                        object
                            .get("true_at_and_below")
                            .ok_or("sin true_at_and_below")?,
                    )?,
                    false_at_and_above: VerticalAnchor::parse(
                        object
                            .get("false_at_and_above")
                            .ok_or("sin false_at_and_above")?,
                    )?,
                }),
                other => Err(format!("condición desconocida: {other}")),
            }
        }
        other => Err(format!("forma de condición no reconocida: {other}")),
    }
}

fn string_field(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Result<String, String> {
    object
        .get(name)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("falta \"{name}\""))
}

fn number_field(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Result<f64, String> {
    object
        .get(name)
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| format!("\"{name}\" no es un número"))
}
include!("vanilla_surface/int_field_to_try_apply.rs");
include!("vanilla_surface/next_float_to_the_clay_bands_are.rs");
