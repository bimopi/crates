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

fn int_field(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Result<i32, String> {
    object
        .get(name)
        .and_then(serde_json::Value::as_i64)
        .map(|value| value as i32)
        .ok_or_else(|| format!("\"{name}\" no es un entero"))
}

fn bool_field(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Result<bool, String> {
    object
        .get(name)
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| format!("\"{name}\" no es un booleano"))
}

// ---------------------------------------------------------------------------
// Carga de los dos registros y resolución
// ---------------------------------------------------------------------------

/// Las reglas de superficie de un ajuste, ya resueltas.
pub struct SurfaceRules {
    pub rule: Rule,
}

impl SurfaceRules {
    /// Carga `material_rule/<settings>.json` y resuelve toda la jerarquía.
    pub fn load(
        data_root: &Path,
        settings: &str,
        blocks: &BlockStates,
        worldgen: &VanillaWorldgen,
    ) -> Result<Self, String> {
        let conditions_dir = data_root.join("worldgen/material_condition");
        let rules_dir = data_root.join("worldgen/material_rule");

        let mut raw_conditions: HashMap<String, RawCondition> = HashMap::new();
        for (name, path) in json_files(&conditions_dir) {
            let value = read_json(&path)?;
            raw_conditions.insert(format!("minecraft:{name}"), parse_condition(&value)?);
        }
        let mut raw_rules: HashMap<String, RawRule> = HashMap::new();
        for (name, path) in json_files(&rules_dir) {
            let value = read_json(&path)?;
            raw_rules.insert(format!("minecraft:{name}"), parse_rule(&value)?);
        }

        let root_name = format!("minecraft:{settings}");
        let root = raw_rules
            .get(&root_name)
            .ok_or_else(|| format!("no existe la regla de superficie {root_name}"))?;
        let mut resolver = Resolver {
            raw_rules: &raw_rules,
            raw_conditions: &raw_conditions,
            blocks,
            worldgen,
        };
        let rule = resolver.rule(root, &mut Vec::new())?;
        Ok(Self { rule })
    }
}

struct Resolver<'a> {
    raw_rules: &'a HashMap<String, RawRule>,
    raw_conditions: &'a HashMap<String, RawCondition>,
    blocks: &'a BlockStates,
    worldgen: &'a VanillaWorldgen,
}

impl Resolver<'_> {
    fn rule(&mut self, raw: &RawRule, stack: &mut Vec<String>) -> Result<Rule, String> {
        match raw {
            RawRule::Reference(name) => {
                if stack.iter().any(|seen| seen == name) {
                    return Err(format!("ciclo de reglas en {name}"));
                }
                let target = self
                    .raw_rules
                    .get(name)
                    .ok_or_else(|| format!("regla sin archivo: {name}"))?;
                stack.push(name.clone());
                let rule = self.rule(target, stack);
                stack.pop();
                rule
            }
            RawRule::Block(spec) => Ok(Rule::Block(self.blocks.resolve(spec)?)),
            RawRule::Bandlands => Ok(Rule::Bandlands),
            RawRule::Sequence(list) => Ok(Rule::Sequence(
                list.iter()
                    .map(|entry| self.rule(entry, stack))
                    .collect::<Result<Vec<Rule>, String>>()?,
            )),
            RawRule::Condition(condition, then_run) => Ok(Rule::Condition {
                condition: self.condition(condition, stack)?,
                then_run: Box::new(self.rule(then_run, stack)?),
            }),
            RawRule::OreVein {
                ore_block,
                raw_ore_block,
                filler_block,
                raw_ore_chance,
                density,
                richness,
                filler_gap,
            } => Ok(Rule::OreVein {
                ore_block: self.blocks.resolve(ore_block)?,
                raw_ore_block: self.blocks.resolve(raw_ore_block)?,
                filler_block: self.blocks.resolve(filler_block)?,
                raw_ore_chance: *raw_ore_chance,
                density: self.density(density)?,
                richness: self.density(richness)?,
                filler_gap: self.density(filler_gap)?,
            }),
        }
    }

    fn condition(
        &mut self,
        raw: &RawCondition,
        stack: &mut Vec<String>,
    ) -> Result<Condition, String> {
        Ok(match raw {
            RawCondition::Reference(name) => {
                if stack.iter().any(|seen| seen == name) {
                    return Err(format!("ciclo de condiciones en {name}"));
                }
                let target = self
                    .raw_conditions
                    .get(name)
                    .ok_or_else(|| format!("condición sin archivo: {name}"))?;
                stack.push(name.clone());
                let condition = self.condition(target, stack);
                stack.pop();
                condition?
            }
            RawCondition::AbovePreliminarySurface => Condition::AbovePreliminarySurface,
            RawCondition::Hole => Condition::Hole,
            RawCondition::Steep => Condition::Steep,
            RawCondition::Biome(names) => Condition::Biome(names.clone()),
            RawCondition::NoiseThreshold {
                noise,
                min,
                max,
                is_3d,
            } => Condition::NoiseThreshold {
                noise: noise.clone(),
                sampler: self.worldgen.noise(noise),
                min: *min,
                max: *max,
                is_3d: *is_3d,
            },
            RawCondition::Not(inner) => Condition::Not(Box::new(self.condition(inner, stack)?)),
            RawCondition::StoneDepth {
                offset,
                add_surface_depth,
                secondary_depth_range,
                ceiling,
            } => Condition::StoneDepth {
                offset: *offset,
                add_surface_depth: *add_surface_depth,
                secondary_depth_range: *secondary_depth_range,
                ceiling: *ceiling,
            },
            RawCondition::Water {
                offset,
                surface_depth_multiplier,
                add_stone_depth,
            } => Condition::Water {
                offset: *offset,
                surface_depth_multiplier: *surface_depth_multiplier,
                add_stone_depth: *add_stone_depth,
            },
            RawCondition::YAbove {
                anchor,
                surface_depth_multiplier,
                add_stone_depth,
            } => Condition::YAbove {
                anchor: *anchor,
                surface_depth_multiplier: *surface_depth_multiplier,
                add_stone_depth: *add_stone_depth,
            },
            RawCondition::VerticalGradient {
                random_name,
                true_at_and_below,
                false_at_and_above,
            } => Condition::VerticalGradient {
                random: self
                    .worldgen
                    .positional_state()
                    .from_hash_of(random_name)
                    .fork_positional(),
                true_at_and_below: *true_at_and_below,
                false_at_and_above: *false_at_and_above,
            },
        })
    }

    fn density(&self, value: &serde_json::Value) -> Result<Arc<Density>, String> {
        self.worldgen.resolve_inline(value)
    }
}

fn json_files(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let mut out = Vec::new();
    collect_json(dir, "", &mut out);
    out
}

fn collect_json(dir: &Path, prefix: &str, out: &mut Vec<(String, std::path::PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = if prefix.is_empty() {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("")
                .to_owned()
        } else {
            format!(
                "{prefix}/{}",
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("")
            )
        };
        if path.is_dir() {
            collect_json(&path, &name, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            out.push((name, path));
        }
    }
}

fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
}

// ---------------------------------------------------------------------------
// El sistema: ruidos, bandas de arcilla y el recorrido
// ---------------------------------------------------------------------------

/// El estado del recorrido de una columna, que las reglas leen.
#[derive(Debug, Clone)]
pub struct SurfaceContext {
    pub surface_depth: i32,
    pub surface_secondary: f64,
    pub min_surface_level: i32,
    pub surface_gradient_x: i32,
    pub surface_gradient_z: i32,
    pub water_height: i32,
    pub stone_depth_above: i32,
    pub stone_depth_below: i32,
    pub block_x: i32,
    pub block_y: i32,
    pub block_z: i32,
}

/// Todo lo que el sistema necesita del mundo que reescribe.
pub trait SurfaceWorld {
    fn chunk_min_x(&self) -> i32;
    fn chunk_min_z(&self) -> i32;
    fn min_y(&self) -> i32;
    fn max_y(&self) -> i32;
    fn block(&self, x: i32, y: i32, z: i32) -> i32;
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: i32);
    /// Altura `WORLD_SURFACE_WG`: el bloque no aire más alto, más uno.
    fn surface_height(&self, x: i32, z: i32) -> i32;
    /// ¿El bioma de la posición es uno de `name`? Evita copiar el nombre en cada bloque.
    fn has_biome(&self, x: i32, y: i32, z: i32, name: &str) -> bool;
    /// Nivel de superficie preliminar (`find_top_surface` en y=0) ya redondeado hacia abajo.
    fn preliminary_surface_level(&self, x: i32, z: i32) -> i32;
    /// Valor de una función de densidad de las reglas (las vetas de mineral) en un bloque.
    fn density(&self, density: &Density, x: i32, y: i32, z: i32) -> f32;
}

impl SurfaceContext {
    fn evaluate<W: SurfaceWorld>(
        &mut self,
        condition: &Condition,
        system: &SurfaceSystem,
        world: &W,
    ) -> bool {
        match condition {
            Condition::AbovePreliminarySurface => self.block_y >= self.min_surface_level,
            Condition::Hole => self.surface_depth <= 0,
            Condition::Steep => self.surface_gradient_x <= -4 || self.surface_gradient_z >= 4,
            Condition::Not(inner) => !self.evaluate(inner, system, world),
            Condition::Biome(names) => names
                .iter()
                .any(|name| world.has_biome(self.block_x, self.block_y, self.block_z, name)),
            Condition::NoiseThreshold {
                sampler,
                min,
                max,
                is_3d,
                ..
            } => {
                let value = SurfaceSystem::noise(sampler, self, *is_3d);
                value >= *min && value <= *max
            }
            Condition::StoneDepth {
                offset,
                add_surface_depth,
                secondary_depth_range,
                ceiling,
            } => {
                let stone_depth = if *ceiling {
                    self.stone_depth_below
                } else {
                    self.stone_depth_above
                };
                let surface = if *add_surface_depth {
                    self.surface_depth
                } else {
                    0
                };
                let secondary = if *secondary_depth_range == 0 {
                    0
                } else {
                    map(
                        self.surface_secondary,
                        -1.0,
                        1.0,
                        0.0,
                        f64::from(*secondary_depth_range),
                    ) as i32
                };
                stone_depth <= 1 + offset + surface + secondary
            }
            Condition::Water {
                offset,
                surface_depth_multiplier,
                add_stone_depth,
            } => {
                self.water_height == i32::MIN
                    || self.block_y
                        + if *add_stone_depth {
                            self.stone_depth_above
                        } else {
                            0
                        }
                        >= self.water_height
                            + offset
                            + self.surface_depth * surface_depth_multiplier
            }
            Condition::YAbove {
                anchor,
                surface_depth_multiplier,
                add_stone_depth,
            } => {
                self.block_y
                    + if *add_stone_depth {
                        self.stone_depth_above
                    } else {
                        0
                    }
                    >= anchor.resolve(system.min_y, system.max_y)
                        + self.surface_depth * surface_depth_multiplier
            }
            Condition::VerticalGradient {
                random,
                true_at_and_below,
                false_at_and_above,
            } => {
                let true_y = true_at_and_below.resolve(system.min_y, system.max_y);
                let false_y = false_at_and_above.resolve(system.min_y, system.max_y);
                if self.block_y <= true_y {
                    true
                } else if self.block_y >= false_y {
                    false
                } else {
                    let probability = map(
                        f64::from(self.block_y),
                        f64::from(true_y),
                        f64::from(false_y),
                        1.0,
                        0.0,
                    );
                    let mut source = random.at(self.block_x, self.block_y, self.block_z);
                    f64::from(source.next_float()) < probability
                }
            }
        }
    }
}

impl Rule {
    fn try_apply<W: SurfaceWorld>(
        &self,
        context: &mut SurfaceContext,
        system: &SurfaceSystem,
        world: &W,
    ) -> Option<i32> {
        let (x, y, z) = (context.block_x, context.block_y, context.block_z);
        match self {
            Rule::Block(state) => Some(*state),
            Rule::Bandlands => Some(system.band(x, y, z)),
            Rule::Condition {
                condition,
                then_run,
            } => {
                if context.evaluate(condition, system, world) {
                    then_run.try_apply(context, system, world)
                } else {
                    None
                }
            }
            Rule::Sequence(rules) => {
                for rule in rules {
                    if let Some(state) = rule.try_apply(context, system, world) {
                        return Some(state);
                    }
                }
                None
            }
            Rule::OreVein {
                ore_block,
                raw_ore_block,
                filler_block,
                raw_ore_chance,
                density,
                richness,
                filler_gap,
            } => {
                let density_value = world.density(density, x, y, z);
                if density_value <= 0.0 {
                    return None;
                }
                let mut random = system.ore_random(x, y, z);
                if random.next_float() > density_value {
                    return None;
                }
                let richness_value = world.density(richness, x, y, z);
                if random.next_float() < richness_value && world.density(filler_gap, x, y, z) < 0.0
                {
                    Some(if random.next_float() < *raw_ore_chance {
                        *raw_ore_block
                    } else {
                        *ore_block
                    })
                } else {
                    Some(*filler_block)
                }
            }
        }
    }
}

/// Genera números como `RandomSource` de vanilla desde una fuente posicional.
struct PositionalRandom {
    source: XoroshiroRandomSource,
}

impl PositionalRandom {
    fn next_float(&mut self) -> f32 {
        self.source.next_float()
    }

    fn next_double(&mut self) -> f64 {
        self.source.next_double()
    }
}

/// El sistema de superficie: sus ruidos, las bandas de arcilla y el recorrido de columnas.
pub struct SurfaceSystem {
    min_y: i32,
    max_y: i32,
    sea_level: i32,
    surface_noise: Arc<NormalNoise>,
    surface_secondary_noise: Arc<NormalNoise>,
    clay_offset_noise: Arc<NormalNoise>,
    clay_bands: [i32; 192],
    noise_random: XoroshiroPositionalFactory,
    ore_random: XoroshiroPositionalFactory,
}

impl SurfaceSystem {
    /// Crea el sistema con la semilla del mundo y el registro de bloques.
    pub fn new(
        worldgen: &VanillaWorldgen,
        blocks: &BlockStates,
        min_y: i32,
        max_y: i32,
        sea_level: i32,
    ) -> Result<Self, String> {
        let noise_random = worldgen.positional_state();
        let surface_noise = worldgen.noise("minecraft:surface");
        let surface_secondary_noise = worldgen.noise("minecraft:surface_secondary");
        let clay_offset_noise = worldgen.noise("minecraft:clay_bands_offset");
        let mut band_random = noise_random.from_hash_of("minecraft:clay_bands");
        let clay_bands = generate_bands(&mut band_random, blocks)?;
        let ore_random = worldgen
            .positional_state()
            .from_hash_of("minecraft:ore")
            .fork_positional();
        Ok(Self {
            min_y,
            max_y,
            sea_level,
            surface_noise,
            surface_secondary_noise,
            clay_offset_noise,
            clay_bands,
            noise_random,
            ore_random,
        })
    }

    fn noise(noise: &NormalNoise, context: &SurfaceContext, is_3d: bool) -> f64 {
        let y = if is_3d {
            f64::from(context.block_y)
        } else {
            0.0
        };
        f64::from(noise.get(f64::from(context.block_x), y, f64::from(context.block_z)))
    }

    fn ore_random(&self, x: i32, y: i32, z: i32) -> PositionalRandom {
        PositionalRandom {
            source: self.ore_random.at(x, y, z),
        }
    }

    /// `MaterialSystem.getSurfaceDepth`: la profundidad superficial de una columna.
    pub fn surface_depth(&self, x: i32, z: i32) -> i32 {
        let noise = f64::from(self.surface_noise.get(f64::from(x), 0.0, f64::from(z)));
        let mut random = PositionalRandom {
            source: self.noise_random.at(x, 0, z),
        };
        (noise * 2.75 + 3.0 + random.next_double() * 0.25) as i32
    }

    fn surface_secondary(&self, x: i32, z: i32) -> f64 {
        f64::from(
            self.surface_secondary_noise
                .get(f64::from(x), 0.0, f64::from(z)),
        )
    }

    fn band(&self, x: i32, y: i32, z: i32) -> i32 {
        let offset = (f64::from(self.clay_offset_noise.get(f64::from(x), 0.0, f64::from(z))) * 4.0)
            .round() as i32;
        let index =
            (y + offset + self.clay_bands.len() as i32).rem_euclid(self.clay_bands.len() as i32);
        self.clay_bands[index as usize]
    }

    pub fn sea_level(&self) -> i32 {
        self.sea_level
    }

    /// `MaterialSystem.buildSurface`: reescribe la superficie de las 16×16 columnas del chunk.
    pub fn build_surface(&self, rule: &Rule, world: &mut impl SurfaceWorld) {
        let min_x = world.chunk_min_x();
        let min_z = world.chunk_min_z();
        let end_y = world.min_y();
        for x in 0..16i32 {
            for z in 0..16i32 {
                let block_x = min_x + x;
                let block_z = min_z + z;
                let height = world.surface_height(block_x, block_z) + 1;
                let gradient_x = world.surface_height(min_x + (x + 1).min(15), block_z)
                    - world.surface_height(min_x + (x - 1).max(0), block_z);
                let gradient_z = world.surface_height(block_x, min_z + (z + 1).min(15))
                    - world.surface_height(block_x, min_z + (z - 1).max(0));
                let surface_depth = self.surface_depth(block_x, block_z);
                let preliminary = world.preliminary_surface_level(block_x, block_z);
                let mut context = SurfaceContext {
                    surface_depth,
                    surface_secondary: self.surface_secondary(block_x, block_z),
                    min_surface_level: preliminary + surface_depth - 8,
                    surface_gradient_x: gradient_x,
                    surface_gradient_z: gradient_z,
                    water_height: i32::MIN,
                    stone_depth_above: 0,
                    stone_depth_below: 0,
                    block_x,
                    block_y: height,
                    block_z,
                };
                let mut stone_above = 0;
                let mut water_height = i32::MIN;
                let mut next_ceiling_stone_y = i32::MAX;
                let mut y = height;
                while y >= end_y {
                    let old = world.block(block_x, y, block_z);
                    if old == 0 {
                        stone_above = 0;
                        water_height = i32::MIN;
                    } else if super::fluid::is_fluid(old) {
                        if water_height == i32::MIN {
                            water_height = y + 1;
                        }
                    } else {
                        if next_ceiling_stone_y >= y {
                            next_ceiling_stone_y = WAY_BELOW_MIN_Y;
                            let mut lookahead = y - 1;
                            while lookahead >= end_y - 1 {
                                let next = world.block(block_x, lookahead, block_z);
                                if next == 0 || super::fluid::is_fluid(next) {
                                    next_ceiling_stone_y = lookahead + 1;
                                    break;
                                }
                                lookahead -= 1;
                            }
                        }
                        stone_above += 1;
                        context.block_y = y;
                        context.stone_depth_above = stone_above;
                        context.stone_depth_below = y - next_ceiling_stone_y + 1;
                        context.water_height = water_height;
                        if y >= self.min_y && y <= self.max_y {
                            if let Some(state) = rule.try_apply(&mut context, self, world) {
                                world.set_block(block_x, y, block_z, state);
                            }
                        }
                    }
                    y -= 1;
                }
            }
        }
    }
}

/// Las bandas de arcilla de las tierras baldías (`MaterialSystem.generateBands`).
fn generate_bands(
    random: &mut XoroshiroRandomSource,
    blocks: &BlockStates,
) -> Result<[i32; 192], String> {
    let terracotta = blocks.resolve("minecraft:terracotta")?;
    let orange = blocks.resolve("minecraft:orange_terracotta")?;
    let yellow = blocks.resolve("minecraft:yellow_terracotta")?;
    let brown = blocks.resolve("minecraft:brown_terracotta")?;
    let red = blocks.resolve("minecraft:red_terracotta")?;
    let white = blocks.resolve("minecraft:white_terracotta")?;
    let light_gray = blocks.resolve("minecraft:light_gray_terracotta")?;

    let mut bands = [terracotta; 192];
    let mut i = 0;
    while i < bands.len() {
        i += next_int(random, 5) as usize + 1;
        if i < bands.len() {
            bands[i] = orange;
        }
    }
    make_bands(random, &mut bands, 1, yellow);
    make_bands(random, &mut bands, 2, brown);
    make_bands(random, &mut bands, 1, red);
    let white_count = next_range(random, 9, 15);
    let mut placed = 0;
    let mut start = 0usize;
    while placed < white_count && start < bands.len() {
        bands[start] = white;
        if start > 0 && next_bool(random) {
            bands[start - 1] = light_gray;
        }
        if start + 1 < bands.len() && next_bool(random) {
            bands[start + 1] = light_gray;
        }
        start += next_int(random, 16) as usize + 4;
        placed += 1;
    }
    Ok(bands)
}

fn next_int(random: &mut XoroshiroRandomSource, bound: i32) -> i32 {
    random.next_int_bounded(bound)
}

fn next_range(random: &mut XoroshiroRandomSource, min: i32, max: i32) -> i32 {
    min + random.next_int_bounded(max - min + 1)
}

fn next_bool(random: &mut XoroshiroRandomSource) -> bool {
    random.next_long() & 1 != 0
}

/// `MaterialSystem.makeBands`: pinta bandas de un color en posiciones al azar.
fn make_bands(
    random: &mut XoroshiroRandomSource,
    bands: &mut [i32; 192],
    base_width: i32,
    state: i32,
) {
    let band_count = next_range(random, 6, 15);
    for _ in 0..band_count {
        let width = base_width + next_int(random, 3);
        let start = next_int(random, 192);
        for offset in 0..width {
            let index = (start + offset) as usize;
            if index < bands.len() {
                bands[index] = state;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La carpeta de datos del juego, o `None` si no hay ninguna configurada.
    fn data_root() -> Option<std::path::PathBuf> {
        crate::adapters::data_pack::game_data_dir()
    }

    #[test]
    fn block_states_resolve_with_and_without_properties() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let blocks = BlockStates::load(&root.join("blocks.json")).expect("registro de bloques");
        assert_eq!(blocks.resolve("minecraft:stone").unwrap(), 1);
        assert_eq!(blocks.resolve("minecraft:grass_block").unwrap(), 9);
        assert_eq!(
            blocks.resolve("minecraft:grass_block[snowy=true]").unwrap(),
            8
        );
        assert_eq!(
            blocks
                .resolve("minecraft:grass_block[snowy=false]")
                .unwrap(),
            9
        );
        assert!(blocks.resolve("minecraft:no_existe").is_err());
    }

    #[test]
    fn the_overworld_surface_tree_resolves() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let blocks = BlockStates::load(&root.join("blocks.json")).expect("registro de bloques");
        let worldgen = VanillaWorldgen::load(&root, 12_345).expect("generador de vanilla");
        let rules = SurfaceRules::load(&root, "overworld", &blocks, &worldgen)
            .expect("reglas del overworld");
        assert!(matches!(rules.rule, Rule::Sequence(_)));
    }

    #[test]
    fn the_clay_bands_are_deterministic() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let blocks = BlockStates::load(&root.join("blocks.json")).expect("registro de bloques");
        let factory = XoroshiroRandomSource::new(99).fork_positional();
        let first =
            generate_bands(&mut factory.from_hash_of("minecraft:clay_bands"), &blocks).unwrap();
        let factory = XoroshiroRandomSource::new(99).fork_positional();
        let second =
            generate_bands(&mut factory.from_hash_of("minecraft:clay_bands"), &blocks).unwrap();
        assert_eq!(first, second);
    }
}
