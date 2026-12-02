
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
