//! Los tipos de datos de la decoración, leídos del data pack: proveedores de enteros y
//! de alturas, predicados de bloque, pruebas de regla, proveedores de estado y
//! modificadores de colocación. Cada uno sabe muestrearse con la aleatoriedad de
//! vanilla en el mismo orden que el Java.

use std::sync::Arc;

use serde_json::Value;

use super::blocks::BlockRegistry;
use super::random::BitRandom;
use super::region::{HeightmapKind, Region};

// ---------------------------------------------------------------------------
// Enteros
// ---------------------------------------------------------------------------

/// `IntProvider`.
#[derive(Debug, Clone)]
pub enum IntProvider {
    Constant(i32),
    Uniform(i32, i32),
    BiasedToBottom(i32, i32),
    VeryBiasedToBottom(i32, i32),
    Clamped(Box<IntProvider>, i32, i32),
    ClampedNormal {
        mean: f32,
        deviation: f32,
        min: i32,
        max: i32,
    },
    Trapezoid {
        min: i32,
        max: i32,
        plateau: i32,
    },
    Weighted(Vec<(IntProvider, i32)>),
}

fn int(value: &Value, key: &str) -> i32 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0) as i32
}

fn float(value: &Value, key: &str) -> f32 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0) as f32
}

impl IntProvider {
    pub fn parse(value: &Value) -> Self {
        if let Some(number) = value.as_i64() {
            return Self::Constant(number as i32);
        }
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("minecraft:constant");
        match kind.trim_start_matches("minecraft:") {
            "constant" => Self::Constant(int(value, "value")),
            "uniform" => Self::Uniform(int(value, "min_inclusive"), int(value, "max_inclusive")),
            "biased_to_bottom" => {
                Self::BiasedToBottom(int(value, "min_inclusive"), int(value, "max_inclusive"))
            }
            "very_biased_to_bottom" => {
                Self::VeryBiasedToBottom(int(value, "min_inclusive"), int(value, "max_inclusive"))
            }
            "clamped" => Self::Clamped(
                Box::new(Self::parse(value.get("source").unwrap_or(&Value::Null))),
                int(value, "min_inclusive"),
                int(value, "max_inclusive"),
            ),
            "clamped_normal" => Self::ClampedNormal {
                mean: float(value, "mean"),
                deviation: float(value, "deviation"),
                min: int(value, "min_inclusive"),
                max: int(value, "max_inclusive"),
            },
            "trapezoid" => Self::Trapezoid {
                min: int(value, "min"),
                max: int(value, "max"),
                plateau: int(value, "plateau"),
            },
            "weighted_list" => Self::Weighted(
                value
                    .get("distribution")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|entry| {
                        (
                            Self::parse(entry.get("data").unwrap_or(&Value::Null)),
                            int(entry, "weight"),
                        )
                    })
                    .collect(),
            ),
            _ => Self::Constant(0),
        }
    }

    pub fn sample(&self, random: &mut impl BitRandom) -> i32 {
        match self {
            Self::Constant(value) => *value,
            Self::Uniform(min, max) => random.between_inclusive(*min, *max),
            Self::BiasedToBottom(min, max) => {
                let inner = random.next_int_bounded(max - min + 1) + 1;
                min + random.next_int_bounded(inner)
            }
            Self::VeryBiasedToBottom(min, max) => {
                let first = random.next_int_bounded(max - min + 1) + 1;
                let second = random.next_int_bounded(first) + 1;
                min + random.next_int_bounded(second)
            }
            Self::Clamped(source, min, max) => source.sample(random).clamp(*min, *max),
            Self::ClampedNormal {
                mean,
                deviation,
                min,
                max,
            } => {
                let normal = mean + random.next_gaussian() as f32 * deviation;
                normal.clamp(*min as f32, *max as f32) as i32
            }
            Self::Trapezoid { min, max, plateau } => {
                if *plateau == 0 && *max == -*min {
                    return random.next_int_bounded(max + 1) - random.next_int_bounded(max + 1);
                }
                let range = max - min;
                if *plateau == range {
                    return random.between_inclusive(*min, *max);
                }
                let start = (range - plateau) / 2;
                let end = range - start;
                min + random.between_inclusive(0, end) + random.between_inclusive(0, start)
            }
            Self::Weighted(entries) => {
                pick_weighted(entries, random).map_or(0, |entry| entry.sample(random))
            }
        }
    }
}

/// `WeightedList.getRandom`: un entero en el peso total y la entrada que le toca.
pub fn pick_weighted<'a, T>(entries: &'a [(T, i32)], random: &mut impl BitRandom) -> Option<&'a T> {
    let total: i32 = entries.iter().map(|(_, weight)| *weight).sum();
    if total <= 0 {
        return None;
    }
    let mut selection = random.next_int_bounded(total);
    for (entry, weight) in entries {
        selection -= weight;
        if selection < 0 {
            return Some(entry);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Alturas
// ---------------------------------------------------------------------------

/// `VerticalAnchor`.
#[derive(Debug, Clone, Copy)]
pub enum Anchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
}

impl Anchor {
    pub fn parse(value: &Value) -> Self {
        if let Some(n) = value.get("absolute").and_then(Value::as_i64) {
            Self::Absolute(n as i32)
        } else if let Some(n) = value.get("above_bottom").and_then(Value::as_i64) {
            Self::AboveBottom(n as i32)
        } else if let Some(n) = value.get("below_top").and_then(Value::as_i64) {
            Self::BelowTop(n as i32)
        } else {
            Self::Absolute(0)
        }
    }

    /// `resolveY` con el contexto de generación de la dimensión.
    pub fn resolve(self, min_y: i32, height: i32) -> i32 {
        match self {
            Self::Absolute(y) => y,
            Self::AboveBottom(offset) => min_y + offset,
            Self::BelowTop(offset) => height - 1 + min_y - offset,
        }
    }
}

/// `HeightProvider`.
#[derive(Debug, Clone)]
pub enum HeightProvider {
    Constant(Anchor),
    Uniform(Anchor, Anchor),
    Trapezoid(Anchor, Anchor, i32),
    BiasedToBottom(Anchor, Anchor, i32),
    VeryBiasedToBottom(Anchor, Anchor, i32),
    Weighted(Vec<(HeightProvider, i32)>),
}

impl HeightProvider {
    pub fn parse(value: &Value) -> Self {
        let anchor = |key: &str| Anchor::parse(value.get(key).unwrap_or(&Value::Null));
        let kind = value.get("type").and_then(Value::as_str);
        match kind.map(|kind| kind.trim_start_matches("minecraft:")) {
            None => Self::Constant(Anchor::parse(value)),
            Some("constant") => Self::Constant(anchor("value")),
            Some("uniform") => Self::Uniform(anchor("min_inclusive"), anchor("max_inclusive")),
            Some("trapezoid") => Self::Trapezoid(
                anchor("min_inclusive"),
                anchor("max_inclusive"),
                int(value, "plateau"),
            ),
            Some("biased_to_bottom") => Self::BiasedToBottom(
                anchor("min_inclusive"),
                anchor("max_inclusive"),
                value.get("inner").and_then(Value::as_i64).unwrap_or(1) as i32,
            ),
            Some("very_biased_to_bottom") => Self::VeryBiasedToBottom(
                anchor("min_inclusive"),
                anchor("max_inclusive"),
                value.get("inner").and_then(Value::as_i64).unwrap_or(1) as i32,
            ),
            Some("weighted_list") => Self::Weighted(
                value
                    .get("distribution")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|entry| {
                        (
                            Self::parse(entry.get("data").unwrap_or(&Value::Null)),
                            int(entry, "weight"),
                        )
                    })
                    .collect(),
            ),
            Some(_) => Self::Constant(Anchor::Absolute(0)),
        }
    }

    pub fn sample(&self, random: &mut impl BitRandom, min_y: i32, height: i32) -> i32 {
        let resolve = |anchor: &Anchor| anchor.resolve(min_y, height);
        match self {
            Self::Constant(anchor) => resolve(anchor),
            Self::Uniform(low, high) => {
                let (min, max) = (resolve(low), resolve(high));
                if min > max {
                    min
                } else {
                    random.between_inclusive(min, max)
                }
            }
            Self::Trapezoid(low, high, plateau) => {
                let (min, max) = (resolve(low), resolve(high));
                if min > max {
                    return min;
                }
                let range = max - min;
                if *plateau >= range {
                    return random.between_inclusive(min, max);
                }
                let start = (range - plateau) / 2;
                let end = range - start;
                min + random.between_inclusive(0, end) + random.between_inclusive(0, start)
            }
            Self::BiasedToBottom(low, high, inner) => {
                let (min, max) = (resolve(low), resolve(high));
                if max - min - inner < 0 {
                    return min;
                }
                let limit = random.next_int_bounded(max - min - inner + 1);
                random.next_int_bounded(limit + inner) + min
            }
            Self::VeryBiasedToBottom(low, high, inner) => {
                let (min, max) = (resolve(low), resolve(high));
                if max - min - inner < 0 {
                    return min;
                }
                let upper = random.mth_next_int(min + inner, max);
                let biased = random.mth_next_int(min, upper - 1);
                random.mth_next_int(min, biased - 1 + inner)
            }
            Self::Weighted(entries) => pick_weighted(entries, random)
                .map_or(min_y, |entry| entry.sample(random, min_y, height)),
        }
    }
}

// ---------------------------------------------------------------------------
// Estados de bloque
// ---------------------------------------------------------------------------

/// Un `BlockState` del data pack: `"minecraft:x"` o `{"id": ..., "properties": {...}}`
/// (también `Name`/`Properties`, el formato antiguo).
pub fn parse_state(value: &Value, blocks: &BlockRegistry) -> Option<i32> {
    match value {
        Value::String(name) => blocks.default_state(name),
        Value::Object(object) => {
            let name = object
                .get("id")
                .or_else(|| object.get("Name"))
                .and_then(Value::as_str)?;
            let props: Vec<(String, String)> = object
                .get("properties")
                .or_else(|| object.get("Properties"))
                .and_then(Value::as_object)
                .map(|props| {
                    props
                        .iter()
                        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                        .collect()
                })
                .unwrap_or_default();
            blocks.state_with(name, &props)
        }
        _ => None,
    }
}

/// Un conjunto de bloques: lista de nombres o un tag (`#minecraft:x`).
#[derive(Debug, Clone)]
pub enum BlockSet {
    Blocks(Vec<usize>),
    Tag(String),
}

impl BlockSet {
    pub fn parse(value: &Value, blocks: &BlockRegistry) -> Self {
        match value {
            Value::String(text) if text.starts_with('#') => Self::Tag(text[1..].to_owned()),
            Value::String(text) => Self::Blocks(blocks.block_index(text).into_iter().collect()),
            Value::Array(items) => Self::Blocks(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(|name| blocks.block_index(name))
                    .collect(),
            ),
            _ => Self::Blocks(Vec::new()),
        }
    }

    pub fn contains(&self, state: i32, blocks: &BlockRegistry) -> bool {
        match self {
            Self::Blocks(list) => blocks
                .block_of(state)
                .is_some_and(|block| list.contains(&block)),
            Self::Tag(tag) => blocks.in_tag(state, tag),
        }
    }
}

// ---------------------------------------------------------------------------
// Predicados de bloque
// ---------------------------------------------------------------------------

/// `BlockPredicate`.
#[derive(Debug, Clone)]
pub enum BlockPredicate {
    True,
    Not(Box<BlockPredicate>),
    AllOf(Vec<BlockPredicate>),
    AnyOf(Vec<BlockPredicate>),
    MatchingBlocks(BlockSet, (i32, i32, i32)),
    MatchingTag(String, (i32, i32, i32)),
    MatchingFluids(Vec<String>, (i32, i32, i32)),
    Solid((i32, i32, i32)),
    Replaceable((i32, i32, i32)),
    WouldSurvive(i32, (i32, i32, i32)),
    HasSturdyFace((i32, i32, i32), (i32, i32, i32)),
    InsideWorldBounds((i32, i32, i32)),
    VolumeMatch(Box<BlockPredicate>, (i32, i32, i32), (i32, i32, i32)),
}

fn offset(value: &Value) -> (i32, i32, i32) {
    match value.get("offset").and_then(Value::as_array) {
        Some(items) if items.len() == 3 => (
            items[0].as_i64().unwrap_or(0) as i32,
            items[1].as_i64().unwrap_or(0) as i32,
            items[2].as_i64().unwrap_or(0) as i32,
        ),
        _ => (0, 0, 0),
    }
}

/// Dirección por nombre (`up`, `north`...).
pub fn direction(name: &str) -> (i32, i32, i32) {
    match name {
        "up" => (0, 1, 0),
        "down" => (0, -1, 0),
        "north" => (0, 0, -1),
        "south" => (0, 0, 1),
        "west" => (-1, 0, 0),
        "east" => (1, 0, 0),
        _ => (0, 0, 0),
    }
}

// ---------------------------------------------------------------------------
// Pruebas de regla (menas)
// ---------------------------------------------------------------------------

/// `RuleTest`.
#[derive(Debug, Clone)]
pub enum RuleTest {
    Always,
    Tag(String),
    Block(usize),
    State(i32),
    Height(i32, i32),
    Not(Box<RuleTest>),
    AllOf(Vec<RuleTest>),
    AnyOf(Vec<RuleTest>),
    RandomBlock(usize, f32),
    RandomState(i32, f32),
}
include!("model/parse_to_parse.rs");
include!("model/get_to_can_survive.rs");
