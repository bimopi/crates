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

impl BlockPredicate {
    pub fn parse(value: &Value, blocks: &BlockRegistry) -> Self {
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("minecraft:true");
        let list = |key: &str| -> Vec<BlockPredicate> {
            value
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|item| Self::parse(item, blocks))
                .collect()
        };
        match kind.trim_start_matches("minecraft:") {
            "true" => Self::True,
            "not" => Self::Not(Box::new(Self::parse(
                value.get("predicate").unwrap_or(&Value::Null),
                blocks,
            ))),
            "all_of" => Self::AllOf(list("predicates")),
            "any_of" => Self::AnyOf(list("predicates")),
            "matching_blocks" => Self::MatchingBlocks(
                BlockSet::parse(value.get("blocks").unwrap_or(&Value::Null), blocks),
                offset(value),
            ),
            "matching_block_tag" => Self::MatchingTag(
                value
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                offset(value),
            ),
            "matching_fluids" => {
                let fluids = match value.get("fluids") {
                    Some(Value::String(name)) => vec![name.clone()],
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                    _ => Vec::new(),
                };
                Self::MatchingFluids(fluids, offset(value))
            }
            "solid" => Self::Solid(offset(value)),
            "replaceable" => Self::Replaceable(offset(value)),
            "would_survive" => Self::WouldSurvive(
                value
                    .get("state")
                    .and_then(|state| parse_state(state, blocks))
                    .unwrap_or(0),
                offset(value),
            ),
            "has_sturdy_face" => Self::HasSturdyFace(
                direction(
                    value
                        .get("direction")
                        .and_then(Value::as_str)
                        .unwrap_or("up"),
                ),
                offset(value),
            ),
            "inside_world_bounds" => Self::InsideWorldBounds(offset(value)),
            "volume_match" => {
                let corner = |key: &str| match value.get(key).and_then(Value::as_array) {
                    Some(items) if items.len() == 3 => (
                        items[0].as_i64().unwrap_or(0) as i32,
                        items[1].as_i64().unwrap_or(0) as i32,
                        items[2].as_i64().unwrap_or(0) as i32,
                    ),
                    _ => (0, 0, 0),
                };
                Self::VolumeMatch(
                    Box::new(Self::parse(
                        value.get("match").unwrap_or(&Value::Null),
                        blocks,
                    )),
                    corner("min"),
                    corner("max"),
                )
            }
            // `unobstructed` mira entidades: en la generación no hay ninguna.
            _ => Self::True,
        }
    }

    pub fn test(&self, ctx: &Ctx<'_, '_>, x: i32, y: i32, z: i32) -> bool {
        let at =
            |offset: &(i32, i32, i32)| ctx.region.get(x + offset.0, y + offset.1, z + offset.2);
        match self {
            Self::True => true,
            Self::Not(inner) => !inner.test(ctx, x, y, z),
            Self::AllOf(items) => items.iter().all(|item| item.test(ctx, x, y, z)),
            Self::AnyOf(items) => items.iter().any(|item| item.test(ctx, x, y, z)),
            Self::MatchingBlocks(set, offset) => set.contains(at(offset), ctx.blocks),
            Self::MatchingTag(tag, offset) => ctx.blocks.in_tag(at(offset), tag),
            Self::MatchingFluids(fluids, offset) => {
                let state = at(offset);
                fluids.iter().any(|fluid| ctx.fluid_matches(state, fluid))
            }
            Self::Solid(offset) => ctx.is_solid(at(offset)),
            Self::Replaceable(offset) => ctx.is_replaceable(at(offset)),
            Self::WouldSurvive(state, offset) => {
                ctx.can_survive(*state, x + offset.0, y + offset.1, z + offset.2)
            }
            Self::HasSturdyFace(_, offset) => ctx.is_solid(at(offset)),
            Self::InsideWorldBounds(offset) => !ctx.region.outside_build_height(y + offset.1),
            Self::VolumeMatch(inner, min, max) => (min.0..=max.0).all(|ox| {
                (min.2..=max.2)
                    .all(|oz| (min.1..=max.1).all(|oy| inner.test(ctx, x + ox, y + oy, z + oz)))
            }),
        }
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

impl RuleTest {
    pub fn parse(value: &Value, blocks: &BlockRegistry) -> Self {
        let kind = value
            .get("predicate_type")
            .and_then(Value::as_str)
            .unwrap_or("minecraft:always_true");
        let list = || -> Vec<RuleTest> {
            value
                .get("rules")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|item| Self::parse(item, blocks))
                .collect()
        };
        let block = || {
            value
                .get("block")
                .and_then(Value::as_str)
                .and_then(|name| blocks.block_index(name))
                .unwrap_or(usize::MAX)
        };
        let state = || {
            value
                .get("block_state")
                .and_then(|state| parse_state(state, blocks))
                .unwrap_or(-1)
        };
        match kind.trim_start_matches("minecraft:") {
            "tag_match" => Self::Tag(
                value
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            ),
            "block_match" => Self::Block(block()),
            "blockstate_match" => Self::State(state()),
            "height_match" => {
                Self::Height(int(value, "min_inclusive"), int(value, "max_inclusive"))
            }
            "not" => Self::Not(Box::new(Self::parse(
                value.get("rule").unwrap_or(&Value::Null),
                blocks,
            ))),
            "all_of" => Self::AllOf(list()),
            "any_of" => Self::AnyOf(list()),
            "random_block_match" => Self::RandomBlock(block(), float(value, "probability")),
            "random_blockstate_match" => Self::RandomState(state(), float(value, "probability")),
            _ => Self::Always,
        }
    }

    pub fn test(
        &self,
        state: i32,
        y: i32,
        blocks: &BlockRegistry,
        random: &mut impl BitRandom,
    ) -> bool {
        match self {
            Self::Always => true,
            Self::Tag(tag) => blocks.in_tag(state, tag),
            Self::Block(block) => blocks.block_of(state) == Some(*block),
            Self::State(expected) => state == *expected,
            Self::Height(min, max) => (*min..=*max).contains(&y),
            Self::Not(inner) => !inner.test(state, y, blocks, random),
            Self::AllOf(items) => items.iter().all(|item| item.test(state, y, blocks, random)),
            Self::AnyOf(items) => items.iter().any(|item| item.test(state, y, blocks, random)),
            Self::RandomBlock(block, chance) => {
                blocks.block_of(state) == Some(*block) && random.next_float() < *chance
            }
            Self::RandomState(expected, chance) => {
                state == *expected && random.next_float() < *chance
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Proveedores de estado
// ---------------------------------------------------------------------------

/// `BlockStateProvider`.
#[derive(Debug, Clone)]
pub enum StateProvider {
    Simple(i32),
    Weighted(Vec<(i32, i32)>),
    /// `rotated`: el estado con un eje al azar.
    Rotated(i32),
    /// `randomized_int`: el estado de otro proveedor con una propiedad entera al azar.
    RandomizedInt(Box<StateProvider>, String, IntProvider),
    /// `rule_based`: la primera regla que se cumpla, o el de respaldo.
    RuleBased(
        Vec<(BlockPredicate, StateProvider)>,
        Option<Box<StateProvider>>,
    ),
    /// Proveedores de ruido (`noise_threshold`, `noise`, `dual_noise`): una lista de
    /// estados que se elige con un ruido suave de la posición.
    Noise(Vec<i32>),
}

impl StateProvider {
    /// `getOptionalState`: `None` si una regla no da estado.
    pub fn state(&self, ctx: &mut Ctx<'_, '_>, x: i32, y: i32, z: i32) -> Option<i32> {
        match self {
            Self::Simple(state) => Some(*state),
            Self::Weighted(entries) => pick_weighted(entries, ctx.random).copied(),
            Self::Rotated(state) => {
                let axis = ["x", "y", "z"][ctx.random.next_int_bounded(3) as usize];
                Some(
                    ctx.blocks
                        .with_property(*state, "axis", axis)
                        .unwrap_or(*state),
                )
            }
            Self::RandomizedInt(source, property, values) => {
                let base = source.state(ctx, x, y, z)?;
                let value = values.sample(ctx.random);
                Some(
                    ctx.blocks
                        .with_property(base, property, &value.to_string())
                        .unwrap_or(base),
                )
            }
            Self::RuleBased(rules, fallback) => {
                for (predicate, then) in rules {
                    if predicate.test(ctx, x, y, z) {
                        return then.state(ctx, x, y, z);
                    }
                }
                match fallback {
                    Some(fallback) => fallback.state(ctx, x, y, z),
                    None => None,
                }
            }
            Self::Noise(states) => {
                if states.is_empty() {
                    return None;
                }
                let value = super::noise::smooth(x, z, 0.02);
                let index = ((value * 0.5 + 0.5) * states.len() as f64) as usize;
                Some(states[index.min(states.len() - 1)])
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Colocación
// ---------------------------------------------------------------------------

/// `PlacementModifier`.
#[derive(Debug, Clone)]
pub enum Placement {
    Count(IntProvider),
    InSquare,
    HeightRange(HeightProvider),
    Heightmap(HeightmapKind),
    Biome,
    Filter(BlockPredicate),
    Offset(IntProvider, IntProvider, IntProvider),
    Rarity(i32),
    RandomChance(f32),
    SurfaceWaterDepth(i32),
    EnvironmentScan {
        direction: (i32, i32, i32),
        target: BlockPredicate,
        allowed: BlockPredicate,
        max_steps: i32,
    },
    CountOnEveryLayer(IntProvider),
    NoiseThresholdCount {
        level: f64,
        below: i32,
        above: i32,
    },
    NoiseBasedCount {
        ratio: i32,
        factor: f64,
        offset: f64,
    },
    SurfaceRelativeThreshold(HeightmapKind, i32, i32),
    Fixed(Vec<(i32, i32, i32)>),
    RandomlySelected(Vec<Placement>),
}

impl Placement {
    pub fn parse(value: &Value, blocks: &BlockRegistry) -> Option<Self> {
        let kind = value.get("type").and_then(Value::as_str)?;
        let ints = |key: &str| IntProvider::parse(value.get(key).unwrap_or(&Value::Null));
        Some(match kind.trim_start_matches("minecraft:") {
            "count" => Self::Count(ints("count")),
            "in_square" => Self::InSquare,
            "height_range" => Self::HeightRange(HeightProvider::parse(value.get("height")?)),
            "heightmap" => {
                Self::Heightmap(HeightmapKind::parse(value.get("heightmap")?.as_str()?)?)
            }
            "biome" => Self::Biome,
            "block_predicate_filter" => {
                Self::Filter(BlockPredicate::parse(value.get("predicate")?, blocks))
            }
            "offset" => Self::Offset(ints("x"), ints("y"), ints("z")),
            "rarity_filter" => Self::Rarity(int(value, "chance").max(1)),
            "random_chance" => Self::RandomChance(float(value, "chance")),
            "surface_water_depth_filter" => Self::SurfaceWaterDepth(int(value, "max_water_depth")),
            "environment_scan" => Self::EnvironmentScan {
                direction: direction(value.get("direction_of_search")?.as_str()?),
                target: BlockPredicate::parse(value.get("target_condition")?, blocks),
                allowed: value
                    .get("allowed_search_condition")
                    .map_or(BlockPredicate::True, |allowed| {
                        BlockPredicate::parse(allowed, blocks)
                    }),
                max_steps: int(value, "max_steps"),
            },
            "count_on_every_layer" => Self::CountOnEveryLayer(ints("count")),
            "noise_threshold_count" => Self::NoiseThresholdCount {
                level: value
                    .get("noise_level")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
                below: int(value, "below_noise"),
                above: int(value, "above_noise"),
            },
            "noise_based_count" => Self::NoiseBasedCount {
                ratio: int(value, "noise_to_count_ratio"),
                factor: value
                    .get("noise_factor")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0),
                offset: value
                    .get("noise_offset")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
            },
            "surface_relative_threshold_filter" => Self::SurfaceRelativeThreshold(
                HeightmapKind::parse(value.get("heightmap")?.as_str()?)?,
                value
                    .get("min_inclusive")
                    .and_then(Value::as_i64)
                    .unwrap_or(i64::from(i32::MIN)) as i32,
                value
                    .get("max_inclusive")
                    .and_then(Value::as_i64)
                    .unwrap_or(i64::from(i32::MAX)) as i32,
            ),
            "randomly_selected" => Self::RandomlySelected(
                value
                    .get("placements")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|modifier| Self::parse(modifier, blocks))
                    .collect(),
            ),
            "fixed_placement" => Self::Fixed(
                value
                    .get("positions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|pos| {
                        let items = pos.as_array()?;
                        Some((
                            items.first()?.as_i64()? as i32,
                            items.get(1)?.as_i64()? as i32,
                            items.get(2)?.as_i64()? as i32,
                        ))
                    })
                    .collect(),
            ),
            _ => return None,
        })
    }
}

/// Una característica colocada: la característica y su lista de modificadores.
#[derive(Debug, Clone)]
pub struct PlacedFeature {
    pub id: String,
    pub feature: Arc<super::features::Feature>,
    pub placement: Vec<Placement>,
}

// ---------------------------------------------------------------------------
// Contexto de colocación
// ---------------------------------------------------------------------------

/// Lo que una característica tiene a mano al colocarse.
pub struct Ctx<'r, 'a> {
    pub region: &'r mut Region<'a>,
    pub blocks: &'r BlockRegistry,
    pub random: &'r mut super::random::WorldgenRandom,
    pub library: &'r super::library::Library,
    /// Semilla del mundo (los carvers y algunas características la usan).
    pub seed: i64,
}

impl Ctx<'_, '_> {
    pub fn get(&self, x: i32, y: i32, z: i32) -> i32 {
        self.region.get(x, y, z)
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, state: i32) -> bool {
        self.region.set(x, y, z, state)
    }

    pub fn is_air(&self, state: i32) -> bool {
        super::super::heightmap::is_air(state)
    }

    /// `BlockState.isSolid()` aproximado con el tag `blocks_motion` (sin fluidos).
    pub fn is_solid(&self, state: i32) -> bool {
        super::super::heightmap::blocks_motion(state)
    }

    /// `canBeReplaced`: el aire, los fluidos y lo del tag `replaceable`.
    pub fn is_replaceable(&self, state: i32) -> bool {
        self.is_air(state)
            || self.blocks.in_tag(state, "minecraft:replaceable")
            || self.is_fluid(state)
    }

    pub fn is_fluid(&self, state: i32) -> bool {
        self.blocks.is(state, "minecraft:water") || self.blocks.is(state, "minecraft:lava")
    }

    /// ¿Es agua (fuente o no) o un bloque anegado?
    pub fn is_water(&self, state: i32) -> bool {
        self.blocks.is(state, "minecraft:water")
            || self.blocks.property(state, "waterlogged") == Some("true")
            || [
                "minecraft:kelp",
                "minecraft:kelp_plant",
                "minecraft:seagrass",
                "minecraft:tall_seagrass",
                "minecraft:bubble_column",
            ]
            .iter()
            .any(|name| self.blocks.is(state, name))
    }

    /// ¿Es agua de fuente? (`isSourceOfType(Fluids.WATER)`).
    pub fn is_water_source(&self, state: i32) -> bool {
        (self.blocks.is(state, "minecraft:water")
            && self.blocks.property(state, "level") == Some("0"))
            || self.blocks.property(state, "waterlogged") == Some("true")
    }

    fn fluid_matches(&self, state: i32, fluid: &str) -> bool {
        match fluid.trim_start_matches("minecraft:") {
            "water" => self.is_water_source(state),
            "flowing_water" => {
                self.blocks.is(state, "minecraft:water") && !self.is_water_source(state)
            }
            "lava" => {
                self.blocks.is(state, "minecraft:lava")
                    && self.blocks.property(state, "level") == Some("0")
            }
            "flowing_lava" => {
                self.blocks.is(state, "minecraft:lava")
                    && self.blocks.property(state, "level") != Some("0")
            }
            _ => false,
        }
    }

    /// `BlockState.canSurvive`, para lo que coloca la decoración: plantas sobre tierra,
    /// cactus, caña, plantas acuáticas, nieve y setas. El resto siempre sobrevive.
    pub fn can_survive(&self, state: i32, x: i32, y: i32, z: i32) -> bool {
        let below = self.get(x, y - 1, z);
        let name = self.blocks.name(state).trim_start_matches("minecraft:");
        let blocks = self.blocks;
        match name {
            "cactus" => {
                let sides = [(1, 0), (-1, 0), (0, 1), (0, -1)];
                blocks.in_tag(below, "minecraft:supports_cactus")
                    || blocks.is(below, "minecraft:cactus")
                        && sides
                            .iter()
                            .all(|(dx, dz)| !self.is_solid(self.get(x + dx, y, z + dz)))
            }
            "sugar_cane" => {
                if blocks.is(below, "minecraft:sugar_cane") {
                    return true;
                }
                blocks.in_tag(below, "minecraft:supports_sugar_cane")
                    && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .any(|(dx, dz)| self.is_water(self.get(x + dx, y - 1, z + dz)))
            }
            "kelp" | "kelp_plant" => {
                self.is_water_source(self.get(x, y, z))
                    && !blocks.in_tag(below, "minecraft:cannot_support_kelp")
                    && (self.is_solid(below)
                        || blocks.is(below, "minecraft:kelp_plant")
                        || blocks.is(below, "minecraft:kelp"))
            }
            "seagrass" | "tall_seagrass" => {
                self.is_water_source(self.get(x, y, z))
                    && self.is_solid(below)
                    && !blocks.in_tag(below, "minecraft:cannot_support_seagrass")
            }
            "lily_pad" => self.is_water_source(below),
            "snow" => {
                !blocks.in_tag(below, "minecraft:cannot_support_snow_layer")
                    && (self.is_solid(below)
                        || blocks.in_tag(below, "minecraft:support_override_snow_layer"))
            }
            "brown_mushroom" | "red_mushroom" => self.is_solid(below),
            "dead_bush" | "short_dry_grass" | "tall_dry_grass" => {
                blocks.in_tag(below, "minecraft:supports_dry_vegetation")
            }
            "sweet_berry_bush" | "pumpkin_stem" | "melon_stem" => {
                blocks.in_tag(below, "minecraft:supports_vegetation")
            }
            "cave_vines" | "cave_vines_plant" | "vine" | "glow_lichen" | "hanging_roots"
            | "spore_blossom" => true,
            _ => {
                let plant = blocks.in_tag(state, "minecraft:saplings")
                    || blocks.in_tag(state, "minecraft:small_flowers")
                    || blocks.in_tag(state, "minecraft:flowers")
                    || matches!(
                        name,
                        "short_grass"
                            | "fern"
                            | "tall_grass"
                            | "large_fern"
                            | "bush"
                            | "firefly_bush"
                            | "leaf_litter"
                            | "wildflowers"
                            | "pink_petals"
                            | "mangrove_propagule"
                    );
                if plant {
                    blocks.in_tag(below, "minecraft:supports_vegetation")
                        || (name == "mangrove_propagule"
                            && blocks.in_tag(below, "minecraft:supports_mangrove_propagule"))
                } else {
                    true
                }
            }
        }
    }
}
