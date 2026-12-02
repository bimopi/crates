impl Loader<'_> {

    fn feature_inline(&mut self, value: &Value) -> Feature {
        let blocks = self.blocks;
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let kind = kind.trim_start_matches("minecraft:");
        let predicate = |key: &str| {
            value
                .get(key)
                .map_or(BlockPredicate::True, |p| BlockPredicate::parse(p, blocks))
        };
        let feature = match kind {
            "ore" | "scattered_ore" => {
                let targets = value
                    .get("targets")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|target| {
                        let test = RuleTest::parse(target.get("target")?, blocks);
                        Some((test, parse_state(target.get("state")?, blocks)?))
                    })
                    .collect();
                Some(Feature::Ore {
                    targets,
                    size: value.get("size").and_then(Value::as_i64).unwrap_or(0) as i32,
                    discard_on_air: value
                        .get("discard_chance_on_air_exposure")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    scattered: kind == "scattered_ore",
                })
            }
            "simple_block" => value
                .get("to_place")
                .and_then(|provider| self.provider(provider))
                .map(Feature::SimpleBlock),
            "block_column" => {
                let mut layers = Vec::new();
                for layer in value
                    .get("layers")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(provider) = layer
                        .get("provider")
                        .and_then(|provider| self.provider(provider))
                    {
                        layers.push((
                            IntProvider::parse(layer.get("height").unwrap_or(&Value::Null)),
                            provider,
                        ));
                    }
                }
                Some(Feature::BlockColumn {
                    layers,
                    direction: super::model::direction(
                        value
                            .get("direction")
                            .and_then(Value::as_str)
                            .unwrap_or("up"),
                    ),
                    allowed: predicate("allowed_placement"),
                    prioritize_tip: value
                        .get("prioritize_tip")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
            }
            "random_selector" => {
                let mut features = Vec::new();
                for entry in value
                    .get("features")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let chance = entry.get("chance").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                    let feature = self.placed_holder(entry.get("feature").unwrap_or(&Value::Null));
                    features.push((chance, feature));
                }
                let default = self.placed_holder(value.get("default").unwrap_or(&Value::Null));
                Some(Feature::RandomSelector { features, default })
            }
            "simple_random_selector" => Some(Feature::SimpleRandomSelector(
                self.placed_list(value.get("features")),
            )),
            "random_boolean_selector" => {
                let first = self.placed_holder(value.get("feature_true").unwrap_or(&Value::Null));
                let second = self.placed_holder(value.get("feature_false").unwrap_or(&Value::Null));
                Some(Feature::RandomBoolean(first, second))
            }
            "weighted_random_selector" => {
                let mut entries = Vec::new();
                for entry in value
                    .get("features")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let feature = self.placed_holder(entry.get("data").unwrap_or(&Value::Null));
                    entries.push((
                        feature,
                        entry.get("weight").and_then(Value::as_i64).unwrap_or(1) as i32,
                    ));
                }
                Some(Feature::WeightedRandomSelector(entries))
            }
            "sequence" | "overlay" => {
                Some(Feature::Sequence(self.placed_list(value.get("features"))))
            }
            "tree" => {
                let mut cache: HashMap<String, Option<StateProvider>> = HashMap::new();
                // `TreeConfig::parse` pide los proveedores por un cierre; se resuelven antes.
                for key in ["trunk_provider", "foliage_provider", "below_trunk_provider"] {
                    if let Some(raw) = value.get(key) {
                        let provider = self.provider(raw);
                        cache.insert(raw.to_string(), provider);
                    }
                }
                for decorator in value
                    .get("decorators")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    for key in ["provider", "block_state_provider"] {
                        if let Some(raw) = decorator.get(key) {
                            let provider = self.provider(raw);
                            cache.insert(raw.to_string(), provider);
                        }
                    }
                }
                let lookup = |raw: &Value| cache.get(&raw.to_string()).cloned().flatten();
                TreeConfig::parse(value, blocks, &lookup)
                    .map(|config| Feature::Tree(Box::new(config)))
            }
            "lake" => {
                let fluid = self.provider(value.get("fluid").unwrap_or(&Value::Null));
                let barrier = self.provider(value.get("barrier").unwrap_or(&Value::Null));
                match (fluid, barrier) {
                    (Some(fluid), Some(barrier)) => Some(Feature::Lake {
                        fluid,
                        barrier,
                        can_place: predicate("can_place_feature"),
                        replace_with_air_or_fluid: predicate("can_replace_with_air_or_fluid"),
                        replace_with_barrier: predicate("can_replace_with_barrier"),
                    }),
                    _ => None,
                }
            }
            "spring_feature" => Some(Feature::Spring {
                state: value
                    .get("state")
                    .and_then(|state| parse_state(state, blocks))
                    .unwrap_or(0),
                requires_block_below: value
                    .get("requires_block_below")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                rock_count: value.get("rock_count").and_then(Value::as_i64).unwrap_or(4) as i32,
                hole_count: value.get("hole_count").and_then(Value::as_i64).unwrap_or(1) as i32,
                valid: BlockSet::parse(value.get("valid_blocks").unwrap_or(&Value::Null), blocks),
            }),
            "disk" => value
                .get("state_provider")
                .and_then(|provider| self.provider(provider))
                .map(|provider| Feature::Disk {
                    provider,
                    target: predicate("target"),
                    radius: IntProvider::parse(value.get("radius").unwrap_or(&Value::Null)),
                    half_height: value
                        .get("half_height")
                        .and_then(Value::as_i64)
                        .unwrap_or(1) as i32,
                }),
            "block_blob" => value
                .get("state")
                .and_then(|state| parse_state(state, blocks))
                .map(|state| Feature::BlockBlob {
                    state,
                    can_place_on: predicate("can_place_on"),
                }),
            "freeze_top_layer" => Some(Feature::FreezeTopLayer),
            "monster_room" => Some(Feature::MonsterRoom),
            "geode" => self
                .geode(value)
                .map(|config| Feature::Geode(Box::new(config))),
            "vines" => Some(Feature::Vines),
            "fallen_tree" => {
                let mut decorators = |key: &str| -> Vec<super::features_extra::LogDecorator> {
                    let mut out = Vec::new();
                    for decorator in value
                        .get(key)
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        match decorator
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                        {
                            "minecraft:trunk_vine" => {
                                out.push(super::features_extra::LogDecorator::TrunkVine)
                            }
                            "minecraft:attached_to_logs" => {
                                let Some(provider) = decorator
                                    .get("block_provider")
                                    .and_then(|p| self.provider(p))
                                else {
                                    continue;
                                };
                                let directions = decorator
                                    .get("directions")
                                    .and_then(Value::as_array)
                                    .into_iter()
                                    .flatten()
                                    .filter_map(Value::as_str)
                                    .map(super::model::direction)
                                    .collect();
                                out.push(super::features_extra::LogDecorator::AttachedToLogs {
                                    probability: decorator
                                        .get("probability")
                                        .and_then(Value::as_f64)
                                        .unwrap_or(0.0)
                                        as f32,
                                    directions,
                                    provider,
                                });
                            }
                            _ => {}
                        }
                    }
                    out
                };
                let stump_decorators = decorators("stump_decorators");
                let log_decorators = decorators("log_decorators");
                self.provider(value.get("trunk_provider").unwrap_or(&Value::Null))
                    .map(|trunk| {
                        Feature::FallenTree(Box::new(super::features_extra::FallenTreeConfig {
                            trunk,
                            log_length: IntProvider::parse(
                                value.get("log_length").unwrap_or(&Value::Null),
                            ),
                            stump_decorators,
                            log_decorators,
                        }))
                    })
            }
            "template" => {
                let mut entries = Vec::new();
                for entry in value
                    .get("templates")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some(data) = entry.get("data") else {
                        continue;
                    };
                    let Some(id) = data.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    let Ok(template) = super::template::Template::load(&self.root, id, blocks)
                    else {
                        continue;
                    };
                    let rotations = match data.get("rotations").and_then(Value::as_array) {
                        Some(list) => list
                            .iter()
                            .filter_map(Value::as_str)
                            .filter_map(super::template::Rotation::parse)
                            .collect(),
                        None => super::template::Rotation::ALL.to_vec(),
                    };
                    let weight = entry.get("weight").and_then(Value::as_i64).unwrap_or(1) as i32;
                    entries.push((
                        super::template::TemplateEntry {
                            template,
                            rotations,
                        },
                        weight,
                    ));
                }
                (!entries.is_empty()).then_some(Feature::Template(entries))
            }
            // La lista de pilares del data pack viene vacía: se calculan con la semilla.
            "end_spike" => Some(Feature::EndSpikes),
            "end_island" => Some(Feature::EndIsland),
            "chorus_plant" => Some(Feature::ChorusPlant),
            "end_gateway" => {
                let exit = value
                    .get("exit")
                    .and_then(Value::as_array)
                    .and_then(|list| {
                        if list.len() != 3 {
                            return None;
                        }
                        Some((
                            list[0].as_i64()? as i32,
                            list[1].as_i64()? as i32,
                            list[2].as_i64()? as i32,
                        ))
                    });
                Some(Feature::EndGateway {
                    exit,
                    exact: value.get("exact").and_then(Value::as_bool).unwrap_or(false),
                })
            }
            "no_op" => Some(Feature::NoOp),
            "random_neighbor_spread" => {
                let ints = |key: &str| {
                    IntProvider::parse(value.get(key).unwrap_or(&serde_json::Value::Null))
                };
                self.provider(value.get("block").unwrap_or(&Value::Null))
                    .map(|block| Feature::NeighborSpread {
                        block,
                        accepted: BlockSet::parse(
                            value.get("accepted_neighbors").unwrap_or(&Value::Null),
                            blocks,
                        ),
                        can_replace: predicate("can_replace"),
                        attempts: ints("attempts"),
                        xz_offset: ints("xz_offset"),
                        y_offset: ints("y_offset"),
                    })
            }
            "single_block_pillar" => {
                let block = self.provider(value.get("block").unwrap_or(&Value::Null));
                let cap = value.get("cap_feature").map(|cap| self.placed_holder(cap));
                block.map(|block| Feature::Pillar {
                    block,
                    can_replace: predicate("can_replace"),
                    chance: value
                        .get("chance_to_continue")
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0) as f32,
                    direction: super::model::direction(
                        value
                            .get("direction")
                            .and_then(Value::as_str)
                            .unwrap_or("up"),
                    ),
                    cap,
                })
            }
            "huge_red_mushroom" | "huge_brown_mushroom" => {
                let cap = self.provider(value.get("cap_provider").unwrap_or(&Value::Null));
                let stem = self.provider(value.get("stem_provider").unwrap_or(&Value::Null));
                match (cap, stem) {
                    (Some(cap), Some(stem)) => Some(Feature::HugeMushroom {
                        red: kind == "huge_red_mushroom",
                        cap,
                        stem,
                        radius: value
                            .get("foliage_radius")
                            .and_then(Value::as_i64)
                            .unwrap_or(2) as i32,
                        can_place_on: predicate("can_place_on"),
                    }),
                    _ => None,
                }
            }
            "huge_fungus" => {
                let state = |key: &str| value.get(key).and_then(|state| parse_state(state, blocks));
                match (
                    state("valid_base_block"),
                    state("stem_state"),
                    state("hat_state"),
                    state("decor_state"),
                ) {
                    (Some(base), Some(stem), Some(hat), Some(decor)) => Some(Feature::HugeFungus(
                        Box::new(super::features_extra::FungusConfig {
                            valid_base: blocks.block_of(base).unwrap_or(usize::MAX),
                            stem,
                            hat,
                            decor,
                            replaceable: predicate("replaceable_blocks"),
                            planted: value
                                .get("planted")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        }),
                    )),
                    _ => None,
                }
            }
            "multiface_growth" => value
                .get("block")
                .and_then(|state| parse_state(state, blocks))
                .map(|block| {
                    let flag = |key: &str, default: bool| {
                        value.get(key).and_then(Value::as_bool).unwrap_or(default)
                    };
                    Feature::Multiface(Box::new(super::features_extra::MultifaceConfig {
                        block,
                        search_range: value
                            .get("search_range")
                            .and_then(Value::as_i64)
                            .unwrap_or(10) as i32,
                        floor: flag("can_place_on_floor", false),
                        ceiling: flag("can_place_on_ceiling", false),
                        wall: flag("can_place_on_wall", false),
                        spreading_chance: value
                            .get("chance_of_spreading")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.5) as f32,
                        can_be_placed_on: BlockSet::parse(
                            value.get("can_be_placed_on").unwrap_or(&Value::Null),
                            blocks,
                        ),
                    }))
                }),
            _ => None,
        };
        feature.unwrap_or_else(|| {
            *self.unsupported.entry(kind.to_owned()).or_default() += 1;
            Feature::Unsupported(kind.to_owned())
        })
    }

    fn geode(&mut self, value: &Value) -> Option<GeodeConfig> {
        let blocks = self.blocks;
        let settings = value.get("blocks")?;
        let layers = value.get("layers").unwrap_or(&Value::Null);
        let crack = value.get("crack").unwrap_or(&Value::Null);
        let number = |source: &Value, key: &str, default: f64| {
            source.get(key).and_then(Value::as_f64).unwrap_or(default)
        };
        let ints = |key: &str, min: i32, max: i32| {
            value
                .get(key)
                .map_or(IntProvider::Uniform(min, max), IntProvider::parse)
        };
        let mut provider = |key: &str| self.provider(settings.get(key).unwrap_or(&Value::Null));
        Some(GeodeConfig {
            filling: provider("filling_provider")?,
            inner: provider("inner_layer_provider")?,
            alternate_inner: provider("alternate_inner_layer_provider")?,
            middle: provider("middle_layer_provider")?,
            outer: provider("outer_layer_provider")?,
            inner_placements: settings
                .get("inner_placements")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|state| parse_state(state, blocks))
                .collect(),
            cannot_replace: BlockSet::parse(
                settings.get("cannot_replace").unwrap_or(&Value::Null),
                blocks,
            ),
            invalid_blocks: BlockSet::parse(
                settings.get("invalid_blocks").unwrap_or(&Value::Null),
                blocks,
            ),
            layers: [
                number(layers, "filling", 1.7),
                number(layers, "inner_layer", 2.2),
                number(layers, "middle_layer", 3.2),
                number(layers, "outer_layer", 4.2),
            ],
            crack_chance: number(crack, "generate_crack_chance", 1.0),
            base_crack_size: number(crack, "base_crack_size", 2.0),
            crack_point_offset: number(crack, "crack_point_offset", 2.0) as i32,
            potential_placements_chance: number(value, "use_potential_placements_chance", 0.35),
            alternate_chance: number(value, "use_alternate_layer0_chance", 0.0),
            placements_require_alternate: value
                .get("placements_require_layer0_alternate")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            outer_wall_distance: ints("outer_wall_distance", 4, 5),
            distribution_points: ints("distribution_points", 3, 4),
            point_offset: ints("point_offset", 1, 2),
            min_gen_offset: number(value, "min_gen_offset", -16.0) as i32,
            max_gen_offset: number(value, "max_gen_offset", 16.0) as i32,
            noise_multiplier: number(value, "noise_multiplier", 0.05),
            invalid_threshold: number(value, "invalid_blocks_threshold", 1.0) as i32,
        })
    }
}
