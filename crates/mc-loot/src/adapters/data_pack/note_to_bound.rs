
impl Parser {
    fn note(&mut self, what: impl Into<String>) {
        *self.unsupported.entry(what.into()).or_default() += 1;
    }

    fn table(&mut self, value: &Value, depth: usize) -> Result<LootTable, String> {
        let map = value.as_object().ok_or("la tabla no es un objeto")?;
        let pools = match map.get("pools") {
            None => Vec::new(),
            Some(Value::Array(pools)) => pools
                .iter()
                .map(|pool| self.pool(pool, depth))
                .collect::<Result<_, _>>()?,
            Some(_) => return Err("`pools` no es una lista".into()),
        };
        let modifiers = self.modifiers(map, depth)?;
        Ok(LootTable { pools, modifiers })
    }

    fn pool(&mut self, value: &Value, depth: usize) -> Result<LootPool, String> {
        let map = value.as_object().ok_or("el grupo no es un objeto")?;
        let entries = map
            .get("entries")
            .and_then(Value::as_array)
            .ok_or("el grupo no tiene `entries`")?
            .iter()
            .map(|entry| self.entry(entry, depth))
            .collect::<Result<_, _>>()?;
        Ok(LootPool {
            condition: self.conditions(map, depth)?,
            entries,
            modifiers: self.modifiers(map, depth)?,
            rolls: map
                .get("rolls")
                .map_or(Ok(NumberProvider::ONE), |rolls| self.number(rolls))?,
            bonus_rolls: map
                .get("bonus_rolls")
                .map_or(Ok(NumberProvider::Constant(0.0)), |rolls| {
                    self.number(rolls)
                })?,
        })
    }

    fn entry(&mut self, value: &Value, depth: usize) -> Result<Entry, String> {
        if depth > MAX_DEPTH {
            return Err("entradas demasiado anidadas".into());
        }
        let map = value.as_object().ok_or("la entrada no es un objeto")?;
        let kind = short_type(map, "type").ok_or("entrada sin `type`")?;
        let weight = map.get("weight").and_then(Value::as_i64).unwrap_or(1) as i32;
        let quality = map.get("quality").and_then(Value::as_i64).unwrap_or(0) as i32;
        let name = || {
            map.get("name")
                .and_then(Value::as_str)
                .map(qualify)
                .ok_or_else(|| format!("entrada `{kind}` sin `name`"))
        };
        let kind = match kind.as_str() {
            "item" => EntryKind::Item {
                name: name()?,
                weight,
                quality,
                modifiers: self.modifiers(map, depth)?,
            },
            "empty" => EntryKind::Empty { weight, quality },
            "tag" => {
                // 26.3: `items` con `#tag`, id o lista. Antes: `name` con el tag sin `#`.
                let source = match (map.get("items"), map.get("name")) {
                    (Some(items), _) => items.clone(),
                    (None, Some(Value::String(tag))) if !tag.starts_with('#') => {
                        Value::String(format!("#{tag}"))
                    }
                    (None, Some(other)) => other.clone(),
                    (None, None) => return Err("entrada `tag` sin `items`".into()),
                };
                let mut items: Vec<String> =
                    self.id_set(&source, Registry::Item).into_iter().collect();
                items.sort();
                EntryKind::Tag {
                    items,
                    expand: map.get("expand").and_then(Value::as_bool).unwrap_or(false),
                    weight,
                    quality,
                    modifiers: self.modifiers(map, depth)?,
                }
            }
            "loot_table" => {
                let table = match map.get("value").or_else(|| map.get("name")) {
                    Some(Value::String(id)) => qualify(id),
                    Some(inline @ Value::Object(_)) => {
                        let id = format!("{NAMESPACE}inline/{}", self.inline.len());
                        let table = self.table(inline, depth + 1)?;
                        self.inline.push((id.clone(), table));
                        id
                    }
                    _ => return Err("entrada `loot_table` sin `value`".into()),
                };
                EntryKind::Reference {
                    table,
                    weight,
                    quality,
                    modifiers: self.modifiers(map, depth)?,
                }
            }
            "dynamic" => EntryKind::Dynamic { name: name()? },
            "alternatives" | "group" | "sequence" => {
                let children = map
                    .get("children")
                    .and_then(Value::as_array)
                    .map(|children| {
                        children
                            .iter()
                            .map(|child| self.entry(child, depth + 1))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()?
                    .unwrap_or_default();
                match kind.as_str() {
                    "alternatives" => EntryKind::Alternatives(children),
                    "group" => EntryKind::Group(children),
                    _ => EntryKind::Sequence(children),
                }
            }
            other => {
                self.note(format!("entry:{other}"));
                EntryKind::Empty {
                    weight: 0,
                    quality: 0,
                }
            }
        };
        Ok(Entry {
            condition: self.conditions(map, depth)?,
            kind,
        })
    }

    /// `condition` (26.3) o `conditions` (formato anterior, todas deben cumplirse).
    fn conditions(
        &mut self,
        map: &Map<String, Value>,
        depth: usize,
    ) -> Result<Option<Condition>, String> {
        match map.get("condition").or_else(|| map.get("conditions")) {
            None => Ok(None),
            Some(value) => self.condition(value, depth + 1).map(Some),
        }
    }

    fn condition(&mut self, value: &Value, depth: usize) -> Result<Condition, String> {
        if depth > MAX_DEPTH {
            return Err("condiciones demasiado anidadas (¿ciclo de predicados?)".into());
        }
        match value {
            Value::String(id) => {
                let id = qualify(id);
                let Some(predicate) = self.predicates.get(&id).cloned() else {
                    self.note(format!("predicate:{id}"));
                    return Ok(Condition::Unsupported(id));
                };
                self.condition(&predicate, depth + 1)
            }
            Value::Array(terms) => Ok(Condition::AllOf(
                terms
                    .iter()
                    .map(|term| self.condition(term, depth + 1))
                    .collect::<Result<_, _>>()?,
            )),
            Value::Object(map) => self.condition_object(map, depth),
            _ => Err("condición con forma desconocida".into()),
        }
    }

    fn condition_object(
        &mut self,
        map: &Map<String, Value>,
        depth: usize,
    ) -> Result<Condition, String> {
        let kind = short_type(map, "type")
            .or_else(|| short_type(map, "condition"))
            .ok_or("condición sin `type`")?;
        let terms = |parser: &mut Self| -> Result<Vec<Condition>, String> {
            map.get("terms")
                .and_then(Value::as_array)
                .ok_or("condición compuesta sin `terms`")?
                .iter()
                .map(|term| parser.condition(term, depth + 1))
                .collect()
        };
        Ok(match kind.as_str() {
            "all_of" => Condition::AllOf(terms(self)?),
            "any_of" | "alternative" => Condition::AnyOf(terms(self)?),
            "inverted" => Condition::Inverted(Box::new(
                self.condition(map.get("term").ok_or("`inverted` sin `term`")?, depth + 1)?,
            )),
            "survives_explosion" => Condition::SurvivesExplosion,
            "table_bonus" => Condition::TableBonus {
                enchantment: map
                    .get("enchantment")
                    .and_then(Value::as_str)
                    .map(qualify)
                    .ok_or("`table_bonus` sin `enchantment`")?,
                chances: map
                    .get("chances")
                    .and_then(Value::as_array)
                    .ok_or("`table_bonus` sin `chances`")?
                    .iter()
                    .filter_map(Value::as_f64)
                    .map(|chance| chance as f32)
                    .collect(),
            },
            "random_chance" => Condition::RandomChance(
                self.number(map.get("chance").ok_or("`random_chance` sin `chance`")?)?,
            ),
            "match_tool" => match self.tool_predicate(map.get("predicate")) {
                Some(predicate) => Condition::MatchTool(predicate),
                None => self.unsupported_condition("match_tool:predicado"),
            },
            "match_block" => {
                Condition::MatchBlock(self.block_predicate(map.get("blocks"), map.get("state")))
            }
            // Formato anterior a 26.3.
            "block_state_property" => {
                Condition::MatchBlock(self.block_predicate(map.get("block"), map.get("properties")))
            }
            "location_check" => self.location_check(map),
            "entity_properties" => self.entity_properties(map),
            "killed_by_player" => Condition::KilledByPlayer,
            "random_chance_with_enchanted_bonus" => {
                let linear = match map.get("enchanted_chance") {
                    Some(Value::Number(number)) => LinearLevel {
                        base: number.as_f64().unwrap_or(0.0) as f32,
                        per_level_above_first: 0.0,
                    },
                    Some(Value::Object(level)) => LinearLevel {
                        base: level.get("base").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                        per_level_above_first: level
                            .get("per_level_above_first")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0) as f32,
                    },
                    _ => LinearLevel {
                        base: 0.0,
                        per_level_above_first: 0.0,
                    },
                };
                Condition::RandomChanceWithEnchantedBonus {
                    enchantment: map
                        .get("enchantment")
                        .and_then(Value::as_str)
                        .map(qualify)
                        .unwrap_or_default(),
                    unenchanted: map
                        .get("unenchanted_chance")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    enchanted: linear,
                }
            }
            other => self.unsupported_condition(other),
        })
    }

    /// `entity_properties`: el predicado de entidad que usan las tablas de vanilla.
    fn entity_properties(&mut self, map: &Map<String, Value>) -> Condition {
        let Some(target) = map
            .get("entity")
            .and_then(Value::as_str)
            .and_then(EntityTarget::parse)
        else {
            return self.unsupported_condition("entity_properties:entidad");
        };
        let predicate = map.get("predicate").and_then(Value::as_object);
        if target == EntityTarget::This && predicate.is_none_or(Map::is_empty) {
            return Condition::EntityPresent;
        }
        let mut out = EntityPredicate::default();
        for (key, value) in predicate.into_iter().flatten() {
            let key = key.strip_prefix(NAMESPACE).unwrap_or(key);
            match key {
                "flags" => {
                    for (flag, wanted) in value.as_object().into_iter().flatten() {
                        match (flag.as_str(), wanted.as_bool()) {
                            ("is_on_fire", Some(wanted)) => out.on_fire = Some(wanted),
                            ("is_baby", Some(wanted)) => out.baby = Some(wanted),
                            _ => out.unsupported = true,
                        }
                    }
                }
                "entity_type" => {
                    let mut types = HashSet::new();
                    match value {
                        Value::String(id) if !id.starts_with('#') => {
                            types.insert(qualify(id));
                        }
                        Value::Array(ids) => {
                            types.extend(ids.iter().filter_map(Value::as_str).map(qualify))
                        }
                        _ => out.unsupported = true,
                    }
                    out.entity_types = Some(types);
                }
                "components" => {
                    for (component, wanted) in value.as_object().into_iter().flatten() {
                        match wanted.as_str() {
                            Some(wanted) => {
                                out.components.push((component.clone(), wanted.to_owned()))
                            }
                            None => out.unsupported = true,
                        }
                    }
                }
                "type_specific/sheep" => match value.get("sheared").and_then(Value::as_bool) {
                    Some(sheared) => out.sheared = Some(sheared),
                    None => out.unsupported = true,
                },
                "equipment" => {
                    let only_mainhand = value
                        .as_object()
                        .is_some_and(|slots| slots.keys().all(|slot| slot == "mainhand"));
                    match (only_mainhand, self.tool_predicate(value.get("mainhand"))) {
                        (true, Some(tool)) => out.mainhand = Some(tool),
                        _ => out.unsupported = true,
                    }
                }
                _ => out.unsupported = true,
            }
        }
        if out.unsupported {
            self.note("condition:entity_properties:predicado");
        }
        Condition::EntityProperties {
            target,
            predicate: out,
        }
    }
}

#[derive(Clone, Copy)]
enum Registry {
    Item,
    Block,
    Enchantment,
}

/// Un entero exacto o `{min, max}`.
fn bound(value: &Value) -> IntBound {
    match value {
        Value::Number(number) => {
            let exact = number.as_f64().map(|value| value as i32);
            IntBound {
                min: exact,
                max: exact,
            }
        }
        Value::Object(map) => IntBound {
            min: map.get("min").and_then(Value::as_f64).map(|v| v as i32),
            max: map.get("max").and_then(Value::as_f64).map(|v| v as i32),
        },
        _ => IntBound::default(),
    }
}
