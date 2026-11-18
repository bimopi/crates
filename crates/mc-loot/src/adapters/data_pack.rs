//! Carga de tablas de botín desde la carpeta `data/minecraft` del data pack.
//!
//! Lee `loot_table/**`, `predicate/**` (las condiciones por referencia, como
//! `minecraft:tool/can_silk_touch`) y los tags de objetos y bloques que usan las
//! condiciones. Acepta el formato de 26.3 (`condition` y `modifier`, sueltos o en
//! lista) y el anterior (`conditions` y `functions`, `block_state_property`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use crate::application::LootTables;
use crate::domain::{
    BlockPredicate, BonusFormula, Condition, EnchantmentPredicate, Entry, EntryKind, IntBound,
    LootPool, LootTable, Modifier, ModifierKind, NumberProvider, StateMatch, ToolPredicate,
};
use crate::domain::{EntityPredicate, EntityTarget, LinearLevel, SmeltingTable};

const NAMESPACE: &str = "minecraft:";
const MAX_DEPTH: usize = 32;

/// Resultado de la carga: las tablas y lo que no se pudo portar.
#[derive(Debug, Default)]
pub struct LoadReport {
    pub tables: LootTables,
    /// Tipos sin portar y cuántas veces aparecen. No impiden cargar la tabla.
    pub unsupported: BTreeMap<String, usize>,
    /// Archivos que no se pudieron leer o interpretar.
    pub errors: Vec<String>,
}

/// Carga todo lo que haya bajo `data_root` (la carpeta `data/minecraft`).
pub fn load(data_root: &Path) -> io::Result<LoadReport> {
    let loot_dir = data_root.join("loot_table");
    if !loot_dir.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no existe {}", loot_dir.display()),
        ));
    }
    let item_tags = load_tags(&data_root.join("tags/item"))?;
    let block_tags = load_tags(&data_root.join("tags/block"))?;
    let mut predicates = HashMap::new();
    for (id, value) in read_tree(&data_root.join("predicate"))? {
        predicates.insert(id, value);
    }
    let mut parser = Parser {
        item_tags,
        block_tags,
        predicates,
        smelting: load_smelting(&data_root.join("recipe"))?,
        unsupported: BTreeMap::new(),
        inline: Vec::new(),
    };
    let mut tables = HashMap::new();
    let mut errors = Vec::new();
    for (id, value) in read_tree(&loot_dir)? {
        match parser.table(&value, 0) {
            Ok(table) => {
                tables.insert(id, table);
            }
            Err(error) => errors.push(format!("{id}: {error}")),
        }
    }
    for (id, table) in parser.inline.drain(..) {
        tables.insert(id, table);
    }
    Ok(LoadReport {
        tables: LootTables::new(tables),
        unsupported: parser.unsupported,
        errors,
    })
}

/// Interpreta una tabla suelta (para pruebas y para tablas que no vienen de disco).
pub fn parse_table(value: &Value) -> Result<LootTable, String> {
    let mut parser = Parser {
        item_tags: HashMap::new(),
        block_tags: HashMap::new(),
        predicates: HashMap::new(),
        smelting: SmeltingTable::default(),
        unsupported: BTreeMap::new(),
        inline: Vec::new(),
    };
    parser.table(value, 0)
}

/// Lee todos los `.json` bajo `root` y les da el id `minecraft:<ruta sin extensión>`.
fn read_tree(root: &Path) -> io::Result<Vec<(String, Value)>> {
    let mut out = Vec::new();
    if !root.is_dir() {
        return Ok(out);
    }
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(&dir)? {
            let path = item?.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let Ok(relative) = path
                .with_extension("")
                .strip_prefix(root)
                .map(Path::to_path_buf)
            else {
                continue;
            };
            let id = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let text = fs::read_to_string(&path)?;
            let value = serde_json::from_str(&text).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?;
            out.push((format!("{NAMESPACE}{id}"), value));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Recetas `minecraft:smelting` del data pack: ingrediente (un objeto) → resultado.
fn load_smelting(root: &Path) -> io::Result<SmeltingTable> {
    let mut table = HashMap::new();
    for (_, value) in read_tree(root)? {
        if value.get("type").and_then(Value::as_str) != Some("minecraft:smelting") {
            continue;
        }
        let result = value
            .get("result")
            .and_then(|result| result.get("id").or(Some(result)))
            .and_then(Value::as_str);
        let ingredients: Vec<&str> = match value.get("ingredient") {
            Some(Value::String(id)) => vec![id.as_str()],
            Some(Value::Array(ids)) => ids.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if let Some(result) = result {
            for ingredient in ingredients.into_iter().filter(|id| !id.starts_with('#')) {
                table.insert(qualify(ingredient), qualify(result));
            }
        }
    }
    Ok(std::sync::Arc::new(table))
}

/// Tags ya resueltos (los `#tag` dentro de otros tags se expanden).
fn load_tags(root: &Path) -> io::Result<HashMap<String, HashSet<String>>> {
    let raw: HashMap<String, Vec<String>> = read_tree(root)?
        .into_iter()
        .map(|(id, value)| {
            let values = value
                .get("values")
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| match value {
                            Value::String(id) => Some(id.clone()),
                            Value::Object(map) => {
                                map.get("id").and_then(Value::as_str).map(str::to_owned)
                            }
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            (id, values)
        })
        .collect();
    let mut resolved = HashMap::new();
    for id in raw.keys() {
        let mut out = HashSet::new();
        expand_tag(id, &raw, &mut out, &mut HashSet::new());
        resolved.insert(id.clone(), out);
    }
    Ok(resolved)
}

fn expand_tag(
    id: &str,
    raw: &HashMap<String, Vec<String>>,
    out: &mut HashSet<String>,
    visiting: &mut HashSet<String>,
) {
    if !visiting.insert(id.to_owned()) {
        return;
    }
    for value in raw.get(id).into_iter().flatten() {
        match value.strip_prefix('#') {
            Some(inner) => expand_tag(&qualify(inner), raw, out, visiting),
            None => {
                out.insert(qualify(value));
            }
        }
    }
}

fn qualify(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("{NAMESPACE}{id}")
    }
}

fn short_type(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(Value::as_str)
        .map(|kind| kind.strip_prefix(NAMESPACE).unwrap_or(kind).to_owned())
}

struct Parser {
    item_tags: HashMap<String, HashSet<String>>,
    block_tags: HashMap<String, HashSet<String>>,
    predicates: HashMap<String, Value>,
    /// Recetas de horno, para `furnace_smelt`.
    smelting: SmeltingTable,
    unsupported: BTreeMap<String, usize>,
    /// Tablas escritas dentro de una entrada `loot_table`; se registran con un id propio.
    inline: Vec<(String, LootTable)>,
}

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

    fn unsupported_condition(&mut self, what: &str) -> Condition {
        self.note(format!("condition:{what}"));
        Condition::Unsupported(what.to_owned())
    }

    fn location_check(&mut self, map: &Map<String, Value>) -> Condition {
        let offset = |key| map.get(key).and_then(Value::as_i64).unwrap_or(0) as i32;
        let offset = (offset("offsetX"), offset("offsetY"), offset("offsetZ"));
        let predicate = map.get("predicate").and_then(Value::as_object);
        let only_block =
            predicate.is_none_or(|predicate| predicate.keys().all(|key| key == "block"));
        if !only_block {
            return self.unsupported_condition("location_check:predicado");
        }
        let block = predicate
            .and_then(|predicate| predicate.get("block"))
            .and_then(Value::as_object)
            .map(|block| self.block_predicate(block.get("blocks"), block.get("state")));
        Condition::LocationCheck { offset, block }
    }

    fn block_predicate(&mut self, blocks: Option<&Value>, state: Option<&Value>) -> BlockPredicate {
        let blocks = blocks.map(|blocks| self.id_set(blocks, Registry::Block));
        let state = state
            .and_then(Value::as_object)
            .map(|state| {
                state
                    .iter()
                    .map(|(key, value)| {
                        let expected = match value {
                            Value::String(text) => StateMatch::Exact(text.clone()),
                            Value::Bool(flag) => StateMatch::Exact(flag.to_string()),
                            Value::Number(number) => StateMatch::Exact(number.to_string()),
                            other => StateMatch::Range(bound(other)),
                        };
                        (key.clone(), expected)
                    })
                    .collect()
            })
            .unwrap_or_default();
        BlockPredicate { blocks, state }
    }

    /// Solo `items` y `predicates.minecraft:enchantments`; cualquier otra clave no se porta.
    fn tool_predicate(&mut self, value: Option<&Value>) -> Option<ToolPredicate> {
        let Some(map) = value.and_then(Value::as_object) else {
            return Some(ToolPredicate::default());
        };
        let mut predicate = ToolPredicate::default();
        for (key, value) in map {
            match key.as_str() {
                "items" => predicate.items = Some(self.id_set(value, Registry::Item)),
                "predicates" => {
                    for (component, value) in value.as_object()? {
                        if component != "minecraft:enchantments" {
                            return None;
                        }
                        for wanted in value.as_array()? {
                            let wanted = wanted.as_object()?;
                            predicate.enchantments.push(EnchantmentPredicate {
                                enchantments: wanted
                                    .get("enchantments")
                                    .map(|names| self.id_set(names, Registry::Enchantment)),
                                levels: wanted.get("levels").map(bound).unwrap_or_default(),
                            });
                        }
                    }
                }
                _ => return None,
            }
        }
        Some(predicate)
    }

    /// Un id, un `#tag` o una lista de ids.
    fn id_set(&mut self, value: &Value, registry: Registry) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut add = |parser: &mut Self, id: &str| match id.strip_prefix('#') {
            Some(tag) => {
                let tag = qualify(tag);
                let tags = match registry {
                    Registry::Item => &parser.item_tags,
                    Registry::Block => &parser.block_tags,
                    Registry::Enchantment => {
                        parser.note(format!("tag de encantamientos:{tag}"));
                        return;
                    }
                };
                match tags.get(&tag) {
                    Some(members) => out.extend(members.iter().cloned()),
                    None => parser.note(format!("tag desconocido:{tag}")),
                }
            }
            None => {
                out.insert(qualify(id));
            }
        };
        match value {
            Value::String(id) => add(self, id),
            Value::Array(ids) => {
                for id in ids.iter().filter_map(Value::as_str) {
                    add(self, id);
                }
            }
            _ => {}
        }
        out
    }

    /// `modifier` (26.3: objeto, lista o referencia) o `functions` (formato anterior).
    fn modifiers(
        &mut self,
        map: &Map<String, Value>,
        depth: usize,
    ) -> Result<Vec<Modifier>, String> {
        match map.get("modifier").or_else(|| map.get("functions")) {
            None => Ok(Vec::new()),
            Some(Value::Array(list)) => list
                .iter()
                .map(|modifier| self.modifier(modifier, depth))
                .collect(),
            Some(other) => Ok(vec![self.modifier(other, depth)?]),
        }
    }

    fn modifier(&mut self, value: &Value, depth: usize) -> Result<Modifier, String> {
        let map = match value {
            Value::Object(map) => map,
            Value::String(id) => {
                self.note(format!("modifier por referencia:{id}"));
                return Ok(Modifier::new(ModifierKind::Passthrough(id.clone())));
            }
            _ => return Err("modificador con forma desconocida".into()),
        };
        let kind = short_type(map, "type")
            .or_else(|| short_type(map, "function"))
            .ok_or("modificador sin `type`")?;
        let kind = match kind.as_str() {
            "set_count" => ModifierKind::SetCount {
                count: self.number(map.get("count").ok_or("`set_count` sin `count`")?)?,
                add: map.get("add").and_then(Value::as_bool).unwrap_or(false),
            },
            "apply_bonus" => {
                let parameters = map.get("parameters");
                let parameter = |key| parameters.and_then(|p| p.get(key)).and_then(Value::as_f64);
                let formula = match short_type(map, "formula").as_deref() {
                    Some("ore_drops") => BonusFormula::OreDrops,
                    Some("uniform_bonus_count") => BonusFormula::UniformBonusCount {
                        bonus_multiplier: parameter("bonusMultiplier").unwrap_or(1.0) as i32,
                    },
                    Some("binomial_with_bonus_count") => BonusFormula::BinomialWithBonusCount {
                        extra: parameter("extra").unwrap_or(0.0) as i32,
                        probability: parameter("probability").unwrap_or(0.0) as f32,
                    },
                    other => return Err(format!("fórmula desconocida: {other:?}")),
                };
                ModifierKind::ApplyBonus {
                    enchantment: map
                        .get("enchantment")
                        .and_then(Value::as_str)
                        .map(qualify)
                        .ok_or("`apply_bonus` sin `enchantment`")?,
                    formula,
                }
            }
            "explosion_decay" => ModifierKind::ExplosionDecay,
            "enchanted_count_increase" => ModifierKind::EnchantedCountIncrease {
                enchantment: map
                    .get("enchantment")
                    .and_then(Value::as_str)
                    .map(qualify)
                    .ok_or("`enchanted_count_increase` sin `enchantment`")?,
                count: self.number(
                    map.get("count")
                        .ok_or("`enchanted_count_increase` sin `count`")?,
                )?,
                limit: map.get("limit").and_then(Value::as_i64).unwrap_or(0) as i32,
            },
            "furnace_smelt" => ModifierKind::FurnaceSmelt(self.smelting.clone()),
            "limit_count" => {
                ModifierKind::LimitCount(map.get("limit").map(bound).unwrap_or_default())
            }
            other => {
                self.note(format!("modifier:{other}"));
                ModifierKind::Passthrough(other.to_owned())
            }
        };
        Ok(Modifier {
            condition: self.conditions(map, depth)?,
            kind,
        })
    }

    fn number(&mut self, value: &Value) -> Result<NumberProvider, String> {
        match value {
            Value::Number(number) => Ok(NumberProvider::Constant(
                number.as_f64().unwrap_or(0.0) as f32
            )),
            Value::Object(map) => {
                let kind = short_type(map, "type");
                let field = |parser: &mut Self, key: &str| -> Result<Box<NumberProvider>, String> {
                    parser
                        .number(map.get(key).ok_or_else(|| format!("número sin `{key}`"))?)
                        .map(Box::new)
                };
                match kind.as_deref() {
                    Some("constant") => field(self, "value").map(|value| *value),
                    Some("uniform") | None if map.contains_key("min") => {
                        Ok(NumberProvider::Uniform {
                            min: field(self, "min")?,
                            max: field(self, "max")?,
                        })
                    }
                    Some("binomial") => Ok(NumberProvider::Binomial {
                        n: field(self, "n")?,
                        p: field(self, "p")?,
                    }),
                    other => {
                        self.note(format!("number:{}", other.unwrap_or("?")));
                        Ok(NumberProvider::Constant(0.0))
                    }
                }
            }
            _ => Err("número con forma desconocida".into()),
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
