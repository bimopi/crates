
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
